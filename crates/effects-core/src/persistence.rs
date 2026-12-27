//! Settings and desktop objects share the same single-writer recovery rules.

use std::fs::{self, File};
use std::io::{self, Error, ErrorKind, Read, Write};
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

const LIMIT: u64 = 1024 * 1024;
const SCHEMA: u32 = 1;

pub(super) trait Profile: Serialize + DeserializeOwned + Default {
    const REQUIRED: &'static [&'static str];
    /// Restoring an older backup must never undo a deliberate removal.
    const MIRRORED: bool = false;
}

impl Profile for crate::memory::Memories {
    const REQUIRED: &'static [&'static str] = &["offered", "kept"];
    const MIRRORED: bool = true;
}

impl Profile for crate::Settings {
    const REQUIRED: &'static [&'static str] = &["wallpaper_before"];
}

impl Profile for crate::objects::Objects {
    const REQUIRED: &'static [&'static str] = &["screens"];
}

impl Profile for crate::hesper_schedule::Visits {
    const REQUIRED: &'static [&'static str] = &["day"];
}

fn decode<T: Profile>(bytes: &[u8]) -> io::Result<T> {
    if bytes.len() as u64 > LIMIT {
        return Err(Error::new(ErrorKind::InvalidData, "Profile is too large."));
    }
    let mut json: serde_json::Value = serde_json::from_slice(bytes)?;
    let Some(fields) = json.as_object_mut() else {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "Expected a JSON object.",
        ));
    };
    let schema = fields.remove("schema");
    if schema.as_ref().is_some_and(|schema| *schema != SCHEMA) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Unknown profile version.",
        ));
    }
    // The next save replaces both copies of a mirrored profile, so half of one must not load.
    if (schema.is_some() || T::MIRRORED) && !T::REQUIRED.iter().all(|&key| fields.contains_key(key))
    {
        return Err(Error::new(ErrorKind::InvalidData, "Incomplete profile."));
    }
    if fields.is_empty() {
        return Err(Error::new(ErrorKind::InvalidData, "Empty profile."));
    }
    // Decode the original bytes so duplicate fields are still rejected.
    Ok(serde_json::from_slice(bytes)?)
}

fn read<T: Profile>(path: &Path) -> io::Result<Option<(T, Vec<u8>)>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(meta) if meta.is_file() => {}
        Ok(_) => {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Expected a regular file.",
            ));
        }
        Err(e) => return Err(e),
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    Ok(Some((decode(&bytes)?, bytes)))
}

/// The initial settings read precedes the single-writer lock. Only its owner may repair files.
fn load_raw<T: Profile>(path: &Path, repair: bool) -> io::Result<Option<(T, Vec<u8>)>> {
    let backup = path.with_extension("bak");
    let error = match read(path) {
        Ok(Some((value, bytes))) => {
            // A legacy profile may go many launches without another edit.
            if repair && !backup.try_exists()? {
                replace(&backup, &bytes)?;
            }
            return Ok(Some((value, bytes)));
        }
        Ok(None) => None,
        Err(e) if e.kind() == ErrorKind::Unsupported => return Err(e),
        Err(e) if repair && e.kind() == ErrorKind::InvalidInput => return Err(e),
        Err(e) => Some(e),
    };
    let Some((value, bytes)) = read(&backup)? else {
        return error.map_or(Ok(None), Err);
    };
    if repair {
        if error.is_some() {
            // Keep the original name valid until the replacement is ready, even after a crash.
            for n in 0.. {
                let bad = path.with_extension(format!("corrupt-{n}"));
                match fs::hard_link(path, bad) {
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                    result => result?,
                }
                break;
            }
        }
        replace(path, &bytes)?;
    }
    Ok(Some((value, bytes)))
}

pub(super) fn load<T: Profile>(path: &Path, repair: bool) -> io::Result<T> {
    Ok(load_raw(path, repair)?.map_or_else(T::default, |(value, _)| value))
}

pub(super) fn load_settings(
    path: &Path,
    repair: bool,
    dock_default: bool,
) -> io::Result<crate::Settings> {
    let Some((mut settings, bytes)) = load_raw::<crate::Settings>(path, repair)? else {
        return Ok(crate::Settings {
            dock_support: dock_default,
            ..crate::Settings::default()
        });
    };
    if dock_default {
        let has_valid_dock_support = serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|json| {
                json.get("dock_support")
                    .and_then(serde_json::Value::as_bool)
            })
            .is_some();
        if !has_valid_dock_support {
            settings.dock_support = true;
        }
    }
    Ok(settings)
}

pub(super) fn save<T: Profile>(path: &Path, value: &T) -> io::Result<()> {
    #[derive(Serialize)]
    struct Record<'a, T> {
        schema: u32,
        #[serde(flatten)]
        fields: &'a T,
    }
    let bytes = serde_json::to_vec_pretty(&Record {
        schema: SCHEMA,
        fields: value,
    })?;
    decode::<T>(&bytes)?;
    let current = read::<T>(path)?;
    let backup = path.with_extension("bak");
    if current.is_none() && backup.try_exists()? {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "Recover the profile before saving.",
        ));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Seed the first snapshot too. Never rotate an unreadable primary into the backup.
    let previous = current.as_ref().filter(|_| !T::MIRRORED);
    replace(&backup, previous.map_or(&bytes, |(_, old)| old))?;
    replace(path, &bytes)
}

/// Write and sync a sibling file before replacing the single writer's last good copy.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_beside(path, bytes, |temp| fs::rename(temp, path))
}

/// Writes and syncs a sibling of `path`, which `put` then moves there.
pub fn write_beside(
    path: &Path,
    bytes: &[u8],
    put: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut temp = path.with_extension("partial");
    let mut n = 0;
    let mut file = loop {
        match File::create_new(&temp) {
            Ok(file) => break file,
            Err(e)
                if e.kind() == ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&temp)?.is_file() =>
            {
                // Leave an interrupted writer's bytes alone.
                temp = path.with_extension(format!("partial-{n}"));
                n += 1;
            }
            Err(e) => return Err(e),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        put(&temp)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result?;
    // The new file is already in place, so callers must see success. A failed directory
    // flush only weakens durability across a power loss.
    #[cfg(unix)]
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = File::open(parent).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    fn profile(case: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mistle-{case}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn legacy_profile_and_renamed_cat_round_trip() {
        use crate::{cat::DEFAULT_CAT_NAME, ipc::Command};
        let path = profile("cat-name");
        fs::write(&path, r#"{"fps":20,"cat_enabled":true}"#).unwrap();
        let mut settings = Settings::recover(&path).unwrap();
        assert_eq!(settings.cat_name(), DEFAULT_CAT_NAME);
        assert_eq!(settings.cat_label(), format!("{DEFAULT_CAT_NAME}, cat"));
        for (name, expected) in [("  Çiğdem 🐈‍⬛  ", "Çiğdem 🐈‍⬛"), ("   ", DEFAULT_CAT_NAME)]
        {
            let command = serde_json::json!({"type":"set_cat_name", "name":name});
            settings
                .apply(&Command::parse(&command.to_string()).unwrap())
                .unwrap();
            save(&path, &settings).unwrap();
            settings = Settings::recover(&path).unwrap();
            assert_eq!(settings.cat_name(), expected);
            assert_eq!(settings.cat_label(), format!("{expected}, cat"));
            assert!(settings.cat_enabled());
            assert_eq!(settings.fps, Some(20));
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn old_cat_styles_are_ignored_without_losing_the_coat_or_other_settings() {
        let path = profile("legacy-cat");
        for preview in [true, false] {
            let old = serde_json::json!({
                "schema": 1, "wallpaper_before": [], "fps": 20,
                "cat_enabled": true, "cat_coat": "grey", "cat_preview": preview,
            });
            fs::write(&path, old.to_string()).unwrap();
            let settings = Settings::recover(&path).unwrap();
            assert!(settings.cat_enabled());
            assert_eq!(settings.cat_coat(), crate::CatCoat::Grey);
            assert_eq!(settings.fps, Some(20));
            save(&path, &settings).unwrap();
            assert!(!fs::read_to_string(&path).unwrap().contains("cat_preview"));
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_first_locked_load_protects_an_unedited_legacy_profile() {
        let path = profile("legacy");
        let legacy = br#"{"density":"Heavy","fps":20}"#;
        fs::write(&path, legacy).unwrap();
        let settings = Settings::load(&path);
        let backup = path.with_extension("bak");
        assert!(!backup.exists());
        assert_eq!(Settings::recover(&path).unwrap(), settings);
        assert_eq!(fs::read(&backup).unwrap(), legacy);
        assert_eq!(fs::read(&path).unwrap(), legacy);
        fs::write(&path, b"{").unwrap();
        assert_eq!(Settings::recover(&path).unwrap(), settings);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_the_writer_recovers_and_multiple_bad_originals_survive() {
        let path = profile("quarantine");
        let older = br#"{"fps":20,"wallpaper_before":[["offline","file:///before.jpg"]]}"#;
        fs::write(&path, older).unwrap();
        let expected = Settings::load(&path);
        let mut edited = expected.clone();
        edited.set_wind(2);
        edited.save(&path).unwrap();
        assert_eq!(Settings::load(&path), edited);
        assert_eq!(fs::read(path.with_extension("bak")).unwrap(), older);
        for (n, bad) in [
            b"{".as_slice(),
            b"{}",
            b"[]",
            b"\xff",
            br#"{"schema":1,"fps":20}"#,
        ]
        .into_iter()
        .enumerate()
        {
            fs::write(&path, bad).unwrap();
            assert_eq!(Settings::load(&path), expected);
            assert_eq!(fs::read(&path).unwrap(), bad);
            assert!(edited.save(&path).is_err());
            assert_eq!(Settings::recover(&path).unwrap(), expected);
            assert_eq!(
                fs::read(path.with_extension(format!("corrupt-{n}"))).unwrap(),
                bad
            );
            assert_eq!(fs::read(&path).unwrap(), older);
            assert_eq!(fs::read(path.with_extension("bak")).unwrap(), older);
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn an_unreadable_file_is_archived_without_needing_to_copy_its_contents() {
        use std::os::unix::fs::PermissionsExt;

        let path = profile("unreadable");
        let mut settings = Settings::default();
        settings.set_fps(20);
        settings.save(&path).unwrap();
        fs::write(&path, b"unreadable").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(Settings::load(&path), settings);
        assert_eq!(Settings::recover(&path).unwrap(), settings);
        let archived = path.with_extension("corrupt-0");
        fs::set_permissions(&archived, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read(archived).unwrap(), b"unreadable");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_blocked_repair_still_reads_the_backup_without_replacing_the_bad_path() {
        let path = profile("read-only");
        let mut saved = Settings::default();
        saved.set_fps(15);
        saved.save(&path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert_eq!(Settings::load(&path), saved);
        assert!(Settings::recover(&path).is_err());
        assert!(Settings::default().save(&path).is_err());
        assert!(path.is_dir());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_interrupted_write_cannot_be_mistaken_for_a_backup() {
        let path = profile("interrupted");
        let partial = path.with_extension("partial");
        fs::write(&partial, r#"{"fps":60}"#).unwrap();
        assert_eq!(Settings::recover(&path).unwrap(), Settings::default());
        let mut original = Settings::default();
        original.set_fps(20);
        original.save(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(Settings::recover(&path).unwrap(), original);
        assert_eq!(fs::read_to_string(&partial).unwrap(), r#"{"fps":60}"#);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn unsupported_profiles_and_two_damaged_copies_are_never_overwritten() {
        let path = profile("unrecoverable");
        let backup = path.with_extension("bak");
        Settings::default().save(&path).unwrap();
        let future = br#"{"schema":50,"fps":20,"future":42}"#;
        fs::write(&path, future).unwrap();
        assert_eq!(
            Settings::recover(&path).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
        assert!(Settings::default().save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), future);
        fs::write(&backup, b"{").unwrap();
        fs::write(&path, b"[]").unwrap();
        assert!(Settings::recover(&path).is_err());
        assert!(Settings::default().save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"[]");
        assert_eq!(fs::read(&backup).unwrap(), b"{");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_oversized_save_or_failed_backup_preserves_the_primary() {
        let path = profile("backup-failure");
        let old = br#"{"fps":15}"#;
        fs::write(&path, old).unwrap();
        let large = Settings {
            screens_off: vec!["x".repeat(LIMIT as usize)],
            ..Settings::default()
        };
        assert!(large.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), old);
        fs::create_dir(path.with_extension("bak")).unwrap();
        assert!(Settings::default().save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), old);
        assert!(!path.with_extension("partial").exists());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn dock_default_applies_to_fresh_omitted_and_invalid_profiles_but_honors_explicit_opt_out() {
        let path = profile("dock-default");
        let backup = path.with_extension("bak");

        // Fresh nonexistent profile uses `dock_default`.
        assert_eq!(
            Settings::try_load_with_dock_default(&path, false).unwrap(),
            Settings::default()
        );
        assert_eq!(
            Settings::recover_with_dock_default(&path, false).unwrap(),
            Settings::default()
        );
        assert_eq!(
            Settings::load_with_dock_default(&path, false),
            Settings::default()
        );
        let default_on = Settings {
            dock_support: true,
            ..Settings::default()
        };
        assert_eq!(
            Settings::try_load_with_dock_default(&path, true).unwrap(),
            default_on
        );
        assert_eq!(
            Settings::recover_with_dock_default(&path, true).unwrap(),
            default_on
        );
        assert_eq!(Settings::load_with_dock_default(&path, true), default_on);
        assert!(!path.exists() && !backup.exists());

        // Explicit `"dock_support": false` is always honored even with `dock_default = true`.
        let opt_out = br#"{"fps":20,"dock_support":false,"wallpaper_before":[]}"#;
        fs::write(&path, opt_out).unwrap();
        assert!(
            !Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );
        assert!(
            !Settings::recover_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );
        assert!(!Settings::load_with_dock_default(&path, true).dock_support);
        assert_eq!(
            Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .fps(),
            20
        );

        // Corrupt primary recovering from a backup with `"dock_support": false` still honors opt-out.
        fs::write(&path, b"{").unwrap();
        assert!(
            !Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );
        assert!(
            !Settings::recover_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );
        fs::remove_file(&backup).unwrap();

        // Explicit `"dock_support": true` stays true regardless of `dock_default`.
        fs::write(&path, br#"{"fps":60,"dock_support":true}"#).unwrap();
        assert!(
            Settings::try_load_with_dock_default(&path, false)
                .unwrap()
                .dock_support
        );
        assert!(
            Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );
        assert!(Settings::load_with_dock_default(&path, true).dock_support);

        // Omitted `"dock_support"` defaults to `dock_default`.
        fs::write(&path, br#"{"fps":20}"#).unwrap();
        assert!(
            !Settings::try_load_with_dock_default(&path, false)
                .unwrap()
                .dock_support
        );
        assert!(
            Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );
        assert!(Settings::load_with_dock_default(&path, true).dock_support);
        assert!(
            Settings::recover_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );
        assert_eq!(fs::read(&backup).unwrap(), br#"{"fps":20}"#);
        fs::remove_file(&backup).unwrap();

        // Invalid non-boolean `"dock_support"` falls back to `dock_default` without dropping backups.
        for bad in [
            br#"{"fps":20,"dock_support":null,"wallpaper_before":[["A","file:///a.jpg"]]}"#
                .as_slice(),
            br#"{"fps":20,"dock_support":1,"wallpaper_before":[["A","file:///a.jpg"]]}"#,
            br#"{"fps":20,"dock_support":"false","wallpaper_before":[["A","file:///a.jpg"]]}"#,
            br#"{"fps":20,"dock_support":{"bad":true},"wallpaper_before":[["A","file:///a.jpg"]]}"#,
        ] {
            fs::write(&path, bad).unwrap();
            let off = Settings::try_load_with_dock_default(&path, false).unwrap();
            assert!(!off.dock_support);
            assert_eq!(off.fps(), 20);
            assert_eq!(off.wallpaper_before.get("A"), Some("file:///a.jpg"));

            let on = Settings::try_load_with_dock_default(&path, true).unwrap();
            assert!(on.dock_support);
            assert_eq!(on.fps(), 20);
            assert_eq!(on.wallpaper_before.get("A"), Some("file:///a.jpg"));
        }

        // Corrupt/unreadable or unsupported profiles still return errors from `try_load` / `recover`.
        fs::write(&path, b"not json").unwrap();
        assert!(Settings::try_load_with_dock_default(&path, true).is_err());
        assert!(Settings::recover_with_dock_default(&path, true).is_err());
        assert_eq!(Settings::load_with_dock_default(&path, true), default_on);
        assert_eq!(
            Settings::load_with_dock_default(&path, false),
            Settings::default()
        );

        fs::write(&path, br#"{"schema":99,"fps":20}"#).unwrap();
        assert_eq!(
            Settings::try_load_with_dock_default(&path, true)
                .unwrap_err()
                .kind(),
            ErrorKind::Unsupported
        );
        assert_eq!(
            Settings::recover_with_dock_default(&path, true)
                .unwrap_err()
                .kind(),
            ErrorKind::Unsupported
        );

        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
