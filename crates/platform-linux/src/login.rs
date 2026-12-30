//! Starting with the desktop: an entry in the folder the desktop reads after a login.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use effects_core::{profile, tr, tr_with};

const ENTRY: &str = "app.getmistle.mistle.desktop";

/// The program to start Mistle with. An AppImage runs from a folder that is gone when it ends, so
/// there it is the image itself.
pub fn program() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    // Linux says so once a renewed package has put another one there.
    let there = program.to_str().and_then(|p| p.strip_suffix(" (deleted)"));
    let program = there.map(PathBuf::from).unwrap_or(program);
    let program = image(&program).unwrap_or(program);
    program.is_absolute().then_some(program)
}

/// The AppImage that the running `program` is in.
pub fn image(program: &Path) -> Option<PathBuf> {
    image_in(program, env::var_os("APPDIR"), env::var_os("APPIMAGE"))
}

fn image_in(program: &Path, dir: Option<OsString>, image: Option<OsString>) -> Option<PathBuf> {
    // Whatever an AppImage starts inherits these, so they may be another program's.
    let (_, image) = dir.zip(image).filter(|(dir, _)| program.starts_with(dir))?;
    Some(PathBuf::from(image)).filter(|image| image.is_absolute())
}

fn entry() -> PathBuf {
    profile::config().join("autostart").join(ENTRY)
}

fn contents(program: &Path) -> io::Result<String> {
    let path = program
        .to_str()
        .filter(|path| !path.contains(char::is_control))
        .ok_or(io::ErrorKind::InvalidInput)?;
    let escaped = |path: &str, special: &[char]| {
        let mut out = String::new();
        for c in path.chars() {
            if special.contains(&c) {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    // An argument in quotes first, then a value of the file.
    let quoted = escaped(path, &['"', '`', '$', '\\']).replace('%', "%%");
    let (exec, there) = (escaped(&quoted, &['\\']), escaped(path, &['\\']));
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Mistle\nExec=\"{exec}\"\nTryExec={there}\nIcon=app.getmistle.mistle\nX-GNOME-Autostart-enabled=true\n"
    ))
}

/// Whether the desktop starts Mistle; its own settings may have turned the entry off.
fn is_on(entry: &Path) -> bool {
    let Ok(text) = fs::read_to_string(entry) else {
        return false;
    };
    // Plasma turns it off the first way, and GNOME's tools the second.
    let off = [("Hidden", "true"), ("X-GNOME-Autostart-enabled", "false")];
    !text.lines().any(|line| {
        line.split_once('=')
            .is_some_and(|(name, value)| off.contains(&(name.trim(), value.trim())))
    })
}

fn set_at(entry: &Path, program: &Path, on: bool) -> io::Result<()> {
    if !on {
        return match fs::remove_file(entry) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let contents = contents(program)?;
    if let Some(folder) = entry.parent() {
        fs::create_dir_all(folder)?;
    }
    let part = entry.with_extension("part");
    fs::write(&part, contents)?;
    fs::rename(part, entry)
}

/// `None` where nothing could be started.
pub fn starts_mistle() -> Option<bool> {
    program().map(|_| is_on(&entry()))
}

pub fn set(on: bool) -> Result<(), String> {
    let program = program().ok_or(tr("Launch at Login is unavailable."))?;
    set_at(&entry(), &program, on)
        .map_err(|e| tr_with("Couldn’t change Launch at Login. {0}", &[&e]))
}

/// Follows a program that was moved since it was last started.
pub fn refresh() {
    if starts_mistle() == Some(true)
        && let Err(e) = set(true)
    {
        eprintln!("{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_comes_goes_and_can_be_turned_off_elsewhere() {
        let dir = env::temp_dir().join(format!("mistle-login-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let entry = dir.join("autostart").join(ENTRY);
        assert!(!is_on(&entry));
        set_at(&entry, Path::new("/x"), false).unwrap();
        set_at(&entry, Path::new("/opt/my \"$apps\\100%/mistle"), true).unwrap();
        assert!(is_on(&entry));
        let text = fs::read_to_string(&entry).unwrap();
        assert!(
            text.contains("Exec=\"/opt/my \\\\\"\\\\$apps\\\\\\\\100%%/mistle\"\n"),
            "{text}"
        );
        assert!(text.contains("TryExec=/opt/my \"$apps\\\\100%/mistle\n"));
        for off in [
            format!("{text}Hidden=true\n"),
            text.replace("enabled=true", "enabled=false"),
        ] {
            fs::write(&entry, off).unwrap();
            assert!(!is_on(&entry));
        }
        set_at(&entry, Path::new("/x"), true).unwrap();
        assert!(is_on(&entry));
        set_at(&entry, Path::new("/x"), false).unwrap();
        assert!(!entry.exists());
        assert!(set_at(&entry, Path::new("/a\nb"), true).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_image_is_started_as_a_whole() {
        let os = |s: &str| Some(OsString::from(s));
        let run = |exe: &str, dir, image| image_in(Path::new(exe), dir, image);
        let mounted = "/tmp/.mount_x/usr/bin/mistle";
        let image = "/home/u/Mistle.AppImage";
        let found = run(mounted, os("/tmp/.mount_x"), os(image));
        assert_eq!(found, Some(image.into()));
        for (exe, dir, image) in [
            ("/usr/bin/mistle", os("/tmp/.mount_x"), os(image)),
            ("/usr/bin/mistle", None, None),
            (mounted, os("/tmp/.mount_x"), None),
        ] {
            assert_eq!(run(exe, dir, image), None);
        }
    }
}
