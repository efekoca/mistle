//! New versions. Mistle asks getmistle.app for the latest one once a day, unless the user turned
//! that off. An AppImage is replaced where it lies; for a package the download page opens.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, io};

use ed25519_compact::{PublicKey, Signature};
use effects_core::{ipc, tr, tr_with, word};
use serde::{Deserialize, Serialize};

mod fetch;
mod patch;

/// A test of the updater can be built to look somewhere else.
const FEED: &str = match option_env!("MISTLE_FEED") {
    Some(feed) => feed,
    None => "https://getmistle.app/linux-update.txt",
};
const DOWNLOADS: &str = match option_env!("MISTLE_DOWNLOADS") {
    Some(downloads) => downloads,
    None => "https://github.com/efekoca/mistle/releases/download",
};
/// The key every Mistle checks its updates with, on the Mac too.
const KEY: &str = match option_env!("MISTLE_FEED_KEY") {
    Some(key) => key,
    None => "fe1f9531250b16cf182776d55ab4d6ee110c11b15dd8983d3f78ddb7530fb4a8",
};
pub const PAGE: &str = "https://github.com/efekoca/mistle/releases/latest";

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Not while the desktop still starts.
const SETTLED: Duration = Duration::from_secs(60);
/// After a check that didn't get through.
const RETRY: Duration = Duration::from_secs(60 * 60);
const OFTEN: Duration = Duration::from_secs(10);
const LONGEST_FEED: u64 = 64 * 1024;
const FILE: &str = "updates.json";
/// The new image beside the old one, until it is whole.
const PART: &str = ".Mistle.part";

/// How this copy of Mistle came here, and so how a new one does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    Image(PathBuf),
    /// One of our own packages. Whoever else packs Mistle brings its updates too.
    Package,
}

impl Way {
    pub fn here() -> Option<Self> {
        let program = env::current_exe().ok()?;
        if let Some(image) = crate::login::image(&program) {
            return Some(Self::Image(image));
        }
        let share = program.parent()?.parent()?.join("share/mistle/package");
        share.is_file().then_some(Self::Package)
    }
}

type Version = [u32; 3];

fn version(text: &str) -> Option<Version> {
    let numbers: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
    numbers?.try_into().ok()
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.is_ascii() {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
}

/// A new version, as its signed announcement has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    size: u64,
    sha256: [u8; 32],
}

#[derive(Deserialize)]
struct Announced {
    version: String,
    /// The AppImages by architecture.
    images: HashMap<String, Image>,
}

#[derive(Deserialize)]
struct Image {
    size: u64,
    sha256: String,
}

impl Release {
    /// Reads the feed: a signature in hexadecimal on the first line, then what it signs.
    fn read(feed: &str, key: &str, arch: &str) -> Option<Self> {
        let (signature, text) = feed.split_once('\n')?;
        let signature = Signature::new(unhex(signature.trim_end())?);
        PublicKey::new(unhex(key)?).verify(text, &signature).ok()?;
        let mut announced: Announced = serde_json::from_str(text).ok()?;
        let image = announced.images.remove(arch)?;
        version(&announced.version)?;
        Some(Self {
            version: announced.version,
            size: image.size,
            sha256: unhex(&image.sha256)?,
        })
    }

    fn is_newer(&self, than: &str) -> bool {
        version(&self.version) > version(than)
    }

    fn url(&self) -> String {
        let (version, arch) = (&self.version, env::consts::ARCH);
        format!("{DOWNLOADS}/v{version}/Mistle-{arch}.AppImage")
    }

    fn describes(&self, file: &Path) -> io::Result<bool> {
        let mut file = fs::File::open(file)?;
        if file.metadata()?.len() != self.size {
            return Ok(false);
        }
        let mut hash = hmac_sha256::Hash::new();
        let mut buffer = vec![0; 1 << 20];
        loop {
            match io::Read::read(&mut file, &mut buffer)? {
                0 => return Ok(hash.finalize() == self.sha256),
                n => hash.update(&buffer[..n]),
            }
        }
    }

    /// Puts this version in the place of the AppImage at `image`, which may be running.
    fn install(&self, image: &Path) -> Result<(), String> {
        let folder = image.parent().ok_or(tr("The AppImage has no folder."))?;
        let part = folder.join(PART);
        let installed = self.fetch_to(&part, image).and_then(|()| {
            fetch::try_out(&part, &self.version)?;
            fs::rename(&part, image).map_err(|e| replacing(image, &e))
        });
        if installed.is_err() {
            let _ = fs::remove_file(&part);
        }
        installed
    }

    /// Gets this version into the file `part`: what changed since the one in `image` where that
    /// is enough, or all of it.
    fn fetch_to(&self, part: &Path, image: &Path) -> Result<(), String> {
        const UNFINISHED: &str =
            word("Couldn’t download the update. Check your internet connection, then try again.");
        // Says why nothing can be put here before a long download does.
        fs::File::create(part)
            .and_then(|file| has_room(&file, self.size))
            .map_err(|e| replacing(part, &e))?;
        match self.patch(&self.url(), part, image) {
            Ok(()) if self.describes(part).unwrap_or(false) => return Ok(()),
            Ok(()) => eprintln!("update: the parts don't fit, so all of it comes"),
            Err(e) => eprintln!("update: all of it comes, as {e}"),
        }
        fetch::file(&self.url(), part, self.size).map_err(|e| {
            eprintln!("update: {e}");
            tr(UNFINISHED)
        })?;
        match self.describes(part) {
            Ok(true) => Ok(()),
            Ok(false) => Err(tr("The update arrived damaged. Try again.").into()),
            Err(e) => Err(replacing(part, &e)),
        }
    }

    fn patch(&self, url: &str, part: &Path, image: &Path) -> Result<(), String> {
        let list = format!("{url}.blocks");
        let list = fetch::text(&list, patch::longest_list(self.size))?;
        let blocks = patch::digests(&list, self.size).ok_or("the list of its blocks is odd")?;
        let open = || fs::File::open(image).map_err(|e| e.to_string());
        let found = patch::found(open()?, &blocks).map_err(|e| e.to_string())?;
        let parts = patch::missing(&found, self.size).ok_or("too much of it changed")?;
        let bytes: u64 = parts.iter().map(|p| p.end - p.start).sum();
        eprintln!("update: {bytes} of {} bytes changed", self.size);
        let mut new = fs::File::create(part).map_err(|e| e.to_string())?;
        patch::build(&mut open()?, &mut new, &found, &parts, |part| {
            fetch::part(url, part)
        })
    }
}

/// Whether `size` bytes more fit where `file` is.
#[cfg(unix)]
fn has_room(file: &fs::File, size: u64) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: the descriptor is open for the whole call, which fills in the plain data of `disk`.
    let (known, disk) = unsafe {
        let mut disk = std::mem::zeroed::<libc::statvfs>();
        (libc::fstatvfs(file.as_raw_fd(), &mut disk) == 0, disk)
    };
    #[allow(clippy::unnecessary_cast)]
    let free = (disk.f_bavail as u64).saturating_mul(disk.f_frsize as u64);
    if known && free < size {
        return Err(io::Error::other(tr_with(
            "There is room for {0} MB, and it takes {1} MB.",
            &[&(free / 1_000_000), &(size / 1_000_000)],
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn has_room(_: &fs::File, _: u64) -> io::Result<()> {
    Ok(())
}

fn replacing(file: &Path, e: &io::Error) -> String {
    let folder = file.parent().unwrap_or(file).display();
    tr_with("Couldn’t save the update in {0}. {1}", &[&folder, e])
}

/// What is remembered from one start to the next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    automatic: bool,
    last_check_ms: Option<u64>,
    /// The version the user has already heard of.
    told: Option<String>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            automatic: true,
            last_check_ms: None,
            told: None,
        }
    }
}

impl Kept {
    fn load(path: &Path) -> Self {
        let text = fs::read(path).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        effects_core::replace_file(path, &serde_json::to_vec(self)?)
    }
}

/// What a thread of the updater found out.
#[derive(Debug)]
pub enum News {
    /// The latest version, if the feed could be reached and read.
    Latest(Option<Release>),
    Installed(Result<(), String>),
    /// A package put another program in the place of this one, at this path.
    Replaced(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Resting,
    /// `asked` by the user, who then hears what came of it.
    Checking {
        asked: bool,
    },
    Installing,
}

/// What the agent has to do now.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Tell(String),
    /// Ask for the feed on another thread.
    Check,
    /// Install this on another thread.
    Install(Release, PathBuf),
    OpenPage,
    /// The new version is in place of the program at this path.
    Restart(PathBuf),
}

/// What the tray's menu offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Offer {
    #[default]
    None,
    Update,
    Installing,
}

pub struct Updates {
    way: Way,
    path: PathBuf,
    kept: Kept,
    step: Step,
    release: Option<Release>,
    /// No check by itself before this.
    not_before: Instant,
    /// When to look next whether the program was replaced, and whether it was at the last look.
    look: Instant,
    replaced: bool,
}

impl Updates {
    /// For the agent that owns the folder of `settings`.
    pub fn new(way: Way, settings: &Path, now: Instant) -> Self {
        let path = settings.with_file_name(FILE);
        if let Way::Image(image) = &way {
            // From a download that ended with Mistle.
            let _ = fs::remove_file(image.with_file_name(PART));
        }
        Self {
            way,
            kept: Kept::load(&path),
            path,
            step: Step::Resting,
            release: None,
            not_before: now + SETTLED,
            look: now,
            replaced: false,
        }
    }

    pub fn state(&self) -> ipc::Updates {
        ipc::Updates {
            automatic: self.kept.automatic,
            can_check: self.step == Step::Resting,
            last_check_ms: self.kept.last_check_ms,
            available_version: self.release.as_ref().map(|r| r.version.clone()),
        }
    }

    pub fn offer(&self) -> Offer {
        match (self.step, &self.release) {
            (Step::Installing, _) => Offer::Installing,
            (_, Some(_)) => Offer::Update,
            (_, None) => Offer::None,
        }
    }

    pub fn set_automatic(&mut self, on: bool) -> Result<(), String> {
        let kept = Kept {
            automatic: on,
            ..self.kept.clone()
        };
        kept.save(&self.path)
            .map_err(|e| tr_with("Couldn’t save your choice. {0}", &[&e]))?;
        self.kept = kept;
        Ok(())
    }

    /// The day's check when it is due, or how long until then.
    pub fn mind(&mut self, now: Instant, unix_ms: u64) -> Result<Next, Duration> {
        if !self.kept.automatic || self.step != Step::Resting {
            return Ok(Next::Nothing);
        }
        // A clock set back must not keep the next check years away.
        let last = self.kept.last_check_ms.filter(|last| *last <= unix_ms);
        let due = last.map_or(0, |last| (last + DAY_MS).saturating_sub(unix_ms));
        let wait = Duration::from_millis(due).max(self.not_before.saturating_duration_since(now));
        if !wait.is_zero() {
            return Err(wait);
        }
        self.step = Step::Checking { asked: false };
        Ok(Next::Check)
    }

    /// Whether the package was renewed while this version ran. `program` finds out; it is believed
    /// the second time, when the rest of the package must be there too.
    pub fn renewed(
        &mut self,
        now: Instant,
        program: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<News> {
        if self.way != Way::Package || now < self.look {
            return None;
        }
        self.look = now + OFTEN;
        let program = program();
        let before = std::mem::replace(&mut self.replaced, program.is_some());
        program.filter(|_| before).map(News::Replaced)
    }

    /// The user asks: for the news, or for the version already found.
    pub fn ask(&mut self) -> Next {
        match (self.step, self.release.clone()) {
            (Step::Installing, _) => Next::Nothing,
            (Step::Resting, Some(release)) => match &self.way {
                Way::Image(image) => {
                    self.step = Step::Installing;
                    Next::Install(release, image.clone())
                }
                Way::Package => Next::OpenPage,
            },
            (step, _) => {
                self.step = Step::Checking { asked: true };
                match step {
                    Step::Checking { .. } => Next::Nothing,
                    _ => Next::Check,
                }
            }
        }
    }

    pub fn hear(&mut self, news: News, now: Instant, unix_ms: u64) -> Next {
        let asked = self.step == Step::Checking { asked: true };
        self.step = Step::Resting;
        match news {
            News::Installed(Ok(())) => {
                let Way::Image(image) = &self.way else {
                    return Next::Nothing;
                };
                Next::Restart(image.clone())
            }
            News::Installed(Err(why)) => Next::Tell(why),
            News::Replaced(program) => Next::Restart(program),
            News::Latest(None) => {
                self.not_before = now + RETRY;
                let why = tr(
                    "Couldn’t check for updates. Check your internet connection, then try again.",
                );
                if asked {
                    Next::Tell(why.into())
                } else {
                    Next::Nothing
                }
            }
            News::Latest(Some(release)) => {
                const THIS: &str = env!("CARGO_PKG_VERSION");
                self.kept.last_check_ms = Some(unix_ms);
                let new = release.is_newer(THIS);
                let first = new && self.kept.told.as_ref() != Some(&release.version);
                let version = release.version.clone();
                self.release = new.then_some(release);
                if new {
                    self.kept.told = Some(version.clone());
                }
                if let Err(e) = self.kept.save(&self.path) {
                    eprintln!("the check for updates wasn't noted: {e}");
                }
                match (new, first || asked) {
                    (true, true) => Next::Tell(tr_with(
                        "Mistle {0} is available. Choose Install Update in Mistle’s menu.",
                        &[&version],
                    )),
                    (false, _) if asked => Next::Tell(tr_with(
                        "You have the latest version, Mistle {0}.",
                        &[&THIS],
                    )),
                    _ => Next::Nothing,
                }
            }
        }
    }
}

/// Asks for the latest version. Takes as long as the network does.
pub fn latest() -> News {
    let feed = fetch::text(FEED, LONGEST_FEED).inspect_err(|e| eprintln!("update: {e}"));
    let release = feed.ok().and_then(|feed| {
        let release = Release::read(&feed, KEY, env::consts::ARCH);
        if release.is_none() {
            eprintln!("update: what {FEED} says isn't ours");
        }
        release
    });
    News::Latest(release)
}

/// Takes as long as the download does.
pub fn install(release: &Release, image: &Path) -> News {
    // Since it was found it may have been packed again, or a later one have come.
    let latest = match latest() {
        News::Latest(latest) => {
            latest.filter(|latest| version(&latest.version) >= version(&release.version))
        }
        _ => None,
    };
    News::Installed(latest.as_ref().unwrap_or(release).install(image))
}

/// The program that has taken the place of the one this process runs.
#[cfg(target_os = "linux")]
pub fn successor() -> Option<PathBuf> {
    let program = fs::read_link("/proc/self/exe").ok()?;
    let program = Path::new(program.to_str()?.strip_suffix(" (deleted)")?);
    program.is_file().then(|| program.into())
}

#[cfg(target_os = "linux")]
pub use fetch::{open_page, restart};

#[cfg(test)]
mod tests;
