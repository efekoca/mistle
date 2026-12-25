//! Starting with the desktop: an entry in the folder the desktop reads after a login.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use effects_core::profile;

const ENTRY: &str = "app.getmistle.mistle.desktop";

/// The program to start Mistle with. An AppImage runs from a folder that is gone when it ends, so
/// there it is the image itself.
pub fn program() -> Option<PathBuf> {
    program_in(
        env::current_exe().ok()?,
        env::var_os("APPDIR"),
        env::var_os("APPIMAGE"),
    )
}

fn program_in(exe: PathBuf, dir: Option<OsString>, image: Option<OsString>) -> Option<PathBuf> {
    // Whatever an AppImage starts inherits these, so they may be another program's.
    let image = dir.zip(image).filter(|(dir, _)| exe.starts_with(dir));
    let program = image.map_or(exe, |(_, image)| image.into());
    program.is_absolute().then_some(program)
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
    !text.lines().any(|line| {
        let mut parts = line.splitn(2, '=').map(str::trim);
        parts.next() == Some("Hidden") && parts.next() == Some("true")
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
    let program = program().ok_or("Launch at Login is unavailable.")?;
    set_at(&entry(), &program, on).map_err(|e| format!("Couldn’t change Launch at Login. {e}"))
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
        fs::write(&entry, format!("{text}Hidden=true\n")).unwrap();
        assert!(!is_on(&entry));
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
        let run = |exe: &str, dir, image| {
            let program = program_in(exe.into(), dir, image);
            program.map(|p| p.to_str().unwrap().to_owned())
        };
        let mounted = "/tmp/.mount_x/usr/bin/mistle";
        let image = "/home/u/Mistle.AppImage";
        assert_eq!(
            run(mounted, os("/tmp/.mount_x"), os(image)).as_deref(),
            Some(image)
        );
        assert_eq!(
            run("/usr/bin/mistle", os("/tmp/.mount_x"), os(image)).as_deref(),
            Some("/usr/bin/mistle")
        );
        assert_eq!(
            run("/usr/bin/mistle", None, None).as_deref(),
            Some("/usr/bin/mistle")
        );
        assert_eq!(run("mistle", None, None), None);
    }
}
