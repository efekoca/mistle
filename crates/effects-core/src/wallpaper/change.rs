//! Check the whole desktop before writing anything. The restore record must outlive every
//! change, including a failed scene switch or an unplugged display.

use super::Previous;
use crate::Settings;

pub struct Display {
    pub key: String,
    pub current: Option<String>,
    pub ours: bool,
    pub target: Option<String>,
}

struct Change {
    display: usize,
    key: String,
    from: String,
    was_ours: bool,
    to: String,
}

pub struct Plan {
    changes: Vec<Change>,
    next: Settings,
}

const NO_ORIGINAL: &str = "Mistle can’t reopen your current wallpaper. Choose a picture saved on this Mac in System Settings, then return here.";
const NO_BACKUP: &str = "Mistle can’t find your previous wallpaper. Choose a picture in System Settings, then return here.";
pub const DIFFERENT: &str =
    "This desktop shows another picture. To use Winter Wallpaper here, turn it off and on again.";

impl Plan {
    /// URLs are opaque to the common layer. The platform checks that a picture can be reopened.
    /// `was_on` says whether the user had the wallpaper on before this change.
    pub fn prepare(
        mut next: Settings,
        was_on: bool,
        displays: &[Display],
        readable: impl Fn(&str) -> bool,
    ) -> Result<Self, String> {
        if displays.is_empty() {
            return Err("No connected display.".into());
        }
        let mut changes = Vec::new();
        for (index, d) in displays.iter().enumerate() {
            if displays[..index].iter().any(|other| other.key == d.key) {
                return Err(
                    "Mistle can’t distinguish two displays to restore their pictures separately."
                        .into(),
                );
            }
            let previous = next.wallpaper_before.get(&d.key);
            // The same display can show the same file in more than one Space.
            // Only our picture identifies a desktop that we can restore or update.
            if !next.wallpaper && (!d.ours || previous.is_none()) {
                continue;
            }
            // Our scene can still be up in another Space. Only the user turning the wallpaper on
            // means this desktop too.
            if !d.ours && previous.is_some() && was_on {
                return Err(DIFFERENT.into());
            }
            let current = d.current.as_deref().ok_or(NO_ORIGINAL)?;
            let to = if next.wallpaper {
                let original = if d.ours {
                    previous.ok_or(NO_BACKUP)?
                } else {
                    current
                };
                if !readable(original) {
                    return Err(if d.ours { NO_BACKUP } else { NO_ORIGINAL }.into());
                }
                let target = d
                    .target
                    .as_deref()
                    .filter(|url| readable(url))
                    .ok_or("The selected scene is missing from this build.")?;
                if !d.ours {
                    next.wallpaper_before.push(&d.key, current);
                }
                target.to_owned()
            } else {
                let original = next.wallpaper_before.take(&d.key).expect("checked above");
                if !readable(&original) {
                    return Err(NO_BACKUP.into());
                }
                original
            };
            if current != to {
                changes.push(Change {
                    display: index,
                    key: d.key.clone(),
                    from: current.to_owned(),
                    was_ours: d.ours,
                    to,
                });
            }
        }
        Ok(Self { changes, next })
    }

    /// Save new originals before touching the desktop. Publish the switch, scene and
    /// removal of restored originals only after every display accepts the change.
    pub fn execute(
        self,
        old: &Settings,
        current: impl Fn(usize) -> Option<String>,
        mut persist: impl FnMut(&Settings) -> Result<(), String>,
        mut set: impl FnMut(usize, &str, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        let on = self.next.wallpaper;
        let mut checkpoint = old.clone();
        if on && self.next.wallpaper_before != old.wallpaper_before {
            checkpoint
                .wallpaper_before
                .clone_from(&self.next.wallpaper_before);
            persist(&checkpoint)?;
        }
        let mut applied = 0;
        let result = (|| -> Result<(), String> {
            for change in &self.changes {
                // A Space switch can invalidate the snapshot between display writes.
                if current(change.display).as_ref() != Some(&change.from) {
                    return Err(DIFFERENT.into());
                }
                set(change.display, &change.to, on)?;
                applied += 1;
            }
            if self.next != checkpoint {
                persist(&self.next)?;
            }
            Ok(())
        })();
        let Err(mut error) = result else {
            return Ok(());
        };

        let mut failed = Vec::new();
        for change in self.changes[..applied].iter().rev() {
            // The getter may still report the old picture while the write is in flight.
            let expected =
                current(change.display).is_some_and(|url| url == change.from || url == change.to);
            if !expected || set(change.display, &change.from, change.was_ours).is_err() {
                failed.push(&change.key);
            }
        }
        if !failed.is_empty() {
            error.push_str(" Some displays could not be reverted. The restore record was kept.");
        }
        if &checkpoint != old {
            // An unused backup would block the next attempt on that display.
            checkpoint.wallpaper_before.0.retain(|record| {
                old.wallpaper_before.0.contains(record) || failed.contains(&&record.0)
            });
            if checkpoint.wallpaper_before != self.next.wallpaper_before
                && let Err(cleanup) = persist(&checkpoint)
            {
                error.push_str(&format!(
                    " Couldn’t clear unused restore records. {cleanup}"
                ));
            }
        }
        Err(error)
    }
}

impl Previous {
    pub fn keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        for (key, _) in &self.0 {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        keys
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .rfind(|(k, _)| k == key)
            .map(|(_, url)| url.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn screen(key: &str, url: &str) -> Display {
        Display {
            key: key.into(),
            current: Some(url.into()),
            ours: url.starts_with("winter"),
            target: Some(format!("winter-{key}")),
        }
    }

    fn enabled() -> Settings {
        Settings {
            wallpaper: true,
            ..Settings::default()
        }
    }

    #[test]
    fn all_screens_must_be_recoverable_before_the_first_write() {
        let missing = [screen("a", "first"), screen("b", "gone")];
        assert_eq!(
            Plan::prepare(enabled(), false, &missing, |url| url != "gone")
                .err()
                .as_deref(),
            Some(NO_ORIGINAL)
        );
        let mut unknown = screen("b", "second");
        unknown.current = None;
        assert!(
            Plan::prepare(enabled(), false, &[screen("a", "first"), unknown], |_| true).is_err()
        );
        let mut incomplete = screen("b", "second");
        incomplete.target = None;
        assert!(
            Plan::prepare(
                enabled(),
                false,
                &[screen("a", "first"), incomplete],
                |_| true
            )
            .is_err()
        );
        assert!(
            Plan::prepare(
                enabled(),
                false,
                &[screen("a", "first"), screen("a", "second")],
                |_| true
            )
            .is_err()
        );
        assert!(Plan::prepare(enabled(), false, &[screen("a", "winter-a")], |_| true).is_err());
    }

    #[test]
    fn a_failed_write_cannot_leave_an_unrecorded_wallpaper() {
        let plan = Plan::prepare(enabled(), false, &[screen("a", "original")], |_| true).unwrap();
        let result = plan.execute(
            &Settings::default(),
            |_| panic!("queried OS before recording original"),
            |next| {
                assert!(!next.wallpaper);
                assert_eq!(next.wallpaper_before.get("a"), Some("original"));
                Err("disk full".into())
            },
            |_, _, _| panic!("called OS before recording original"),
        );
        assert_eq!(result, Err("disk full".into()));
    }

    #[test]
    fn a_failed_apply_and_failed_cleanup_leave_only_the_original_on_disk() {
        let old = Settings {
            wallpaper_scene: Some("alpine-village".into()),
            ..Settings::default()
        };
        let mut next = enabled();
        next.wallpaper_scene = Some("pine-valley".into());
        let plan = Plan::prepare(next, false, &[screen("a", "first")], |_| true).unwrap();
        let mut disk = old.clone();
        let mut writes = 0;
        let result = plan.execute(
            &old,
            |_| Some("first".into()),
            |s| {
                writes += 1;
                if writes == 1 {
                    disk = s.clone();
                    Ok(())
                } else {
                    assert_eq!(s, &old);
                    Err("disk full".into())
                }
            },
            |_, _, _| Err("OS failure".into()),
        );
        let error = result.unwrap_err();
        assert!(error.starts_with("OS failure"));
        assert!(error.contains("disk full"));
        assert_eq!(writes, 2);
        let mut expected = old;
        expected.wallpaper_before.remember("a", "first", false);
        assert_eq!(disk, expected);
    }

    #[test]
    fn enabling_publishes_only_after_applying_and_undoes_a_failed_final_save() {
        for fail in [false, true] {
            let old = Settings::default();
            let plan = Plan::prepare(enabled(), false, &[screen("a", "first")], |_| true).unwrap();
            let mut writes = Vec::new();
            let applied = Cell::new(false);
            let result = plan.execute(
                &old,
                |_| Some("first".into()),
                |s| {
                    assert_eq!(s.wallpaper, applied.get());
                    writes.push((s.wallpaper, s.wallpaper_before.get("a").is_some()));
                    if fail && s.wallpaper {
                        Err("disk full".into())
                    } else {
                        Ok(())
                    }
                },
                |_, url, ours| {
                    assert_eq!(url, if ours { "winter-a" } else { "first" });
                    applied.set(ours);
                    Ok(())
                },
            );
            assert_eq!(applied.get(), !fail);
            if fail {
                assert_eq!(result, Err("disk full".into()));
                assert_eq!(writes, [(false, true), (true, true), (false, false)]);
            } else {
                result.unwrap();
                assert_eq!(writes, [(false, true), (true, true)]);
            }
        }
    }

    #[test]
    fn a_failed_display_rolls_back_in_reverse_order_before_clearing_the_record() {
        let plan = Plan::prepare(
            enabled(),
            false,
            &[
                screen("a", "first"),
                screen("b", "second"),
                screen("c", "third"),
            ],
            |_| true,
        )
        .unwrap();
        let events = RefCell::new(Vec::new());
        let result = plan.execute(
            &Settings::default(),
            |i| Some(["first", "second", "third"][i].into()),
            |s| {
                assert!(!s.wallpaper);
                events
                    .borrow_mut()
                    .push(format!("saved {}", s.wallpaper_before.0.len()));
                Ok(())
            },
            |i, url, ours| {
                assert_eq!(ours, url.starts_with("winter"));
                events.borrow_mut().push(url.into());
                if i == 2 {
                    Err("rejected".into())
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result, Err("rejected".into()));
        assert_eq!(
            events.into_inner(),
            [
                "saved 3", "winter-a", "winter-b", "winter-c", "second", "first", "saved 0"
            ]
        );
    }

    #[test]
    fn if_rollback_also_fails_the_recovery_data_is_preserved() {
        let mut old = Settings::default();
        old.wallpaper_before.remember("offline", "saved", false);
        let mut next = old.clone();
        next.wallpaper = true;
        let plan = Plan::prepare(
            next,
            false,
            &[screen("a", "first"), screen("b", "second")],
            |_| true,
        )
        .unwrap();
        let mut disk = old.clone();
        assert!(
            plan.execute(
                &old,
                |i| Some(["first", "second"][i].into()),
                |s| {
                    disk = s.clone();
                    Ok(())
                },
                |i, _, on| if i == 1 || !on {
                    Err("OS failure".into())
                } else {
                    Ok(())
                }
            )
            .is_err()
        );
        assert!(!disk.wallpaper);
        assert_eq!(disk.wallpaper_before.get("offline"), Some("saved"));
        assert_eq!(disk.wallpaper_before.get("a"), Some("first"));
        assert_eq!(disk.wallpaper_before.get("b"), None);
    }

    #[test]
    fn a_failed_final_save_reverts_the_selected_scene_without_rewriting_old_settings() {
        let mut old = enabled();
        old.wallpaper_scene = Some("alpine-village".into());
        old.wallpaper_before.remember("a", "first", false);
        let mut next = old.clone();
        next.wallpaper_scene = Some("pine-valley".into());
        let plan =
            Plan::prepare(next.clone(), true, &[screen("a", "winter-old")], |_| true).unwrap();
        let current = RefCell::new("winter-old".to_owned());
        let mut writes = 0;
        let result = plan.execute(
            &old,
            |_| Some(current.borrow().clone()),
            |s| {
                writes += 1;
                assert_eq!(s, &next);
                assert_eq!(*current.borrow(), "winter-a");
                Err("disk full".into())
            },
            |_, url, ours| {
                assert!(ours);
                current.replace(url.to_owned());
                Ok(())
            },
        );
        assert_eq!(result, Err("disk full".into()));
        assert_eq!(writes, 1);
        assert_eq!(current.into_inner(), "winter-old");
    }

    #[test]
    fn changing_scenes_preserves_originals_and_unplugged_displays_restore_later() {
        let mut old = enabled();
        old.wallpaper_before.remember("a", "first", false);
        old.wallpaper_before.remember("b", "second", false);
        let mut next = old.clone();
        next.wallpaper_scene = Some("pine-valley".into());
        let plan = Plan::prepare(next, true, &[screen("a", "winter-previous")], |_| true).unwrap();
        let mut disk = old.clone();
        plan.execute(
            &old,
            |_| Some("winter-previous".into()),
            |s| {
                disk = s.clone();
                Ok(())
            },
            |i, url, on| {
                assert_eq!((i, url, on), (0, "winter-a", true));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(old.wallpaper_before, disk.wallpaper_before);

        for (key, original) in [("a", "first"), ("b", "second")] {
            let mut next = disk.clone();
            next.wallpaper = false;
            let plan = Plan::prepare(
                next,
                disk.wallpaper,
                &[screen(key, "winter-active")],
                |_| true,
            )
            .unwrap();
            let restored = Cell::new(false);
            plan.execute(
                &disk.clone(),
                |_| Some("winter-active".into()),
                |s| {
                    assert!(restored.get());
                    disk = s.clone();
                    Ok(())
                },
                |_, url, on| {
                    assert_eq!((url, on), (original, false));
                    restored.set(true);
                    Ok(())
                },
            )
            .unwrap();
            assert!(!disk.wallpaper);
            assert!(disk.wallpaper_before.get(key).is_none());
        }
        assert!(disk.wallpaper_before.0.is_empty());
    }

    #[test]
    fn a_space_switch_between_writes_cannot_overwrite_a_manual_picture() {
        let mut old = enabled();
        old.wallpaper_before.remember("a", "first", false);
        old.wallpaper_before.remember("b", "second", false);
        let mut next = old.clone();
        next.wallpaper = false;
        let screens = [screen("a", "winter-a"), screen("b", "winter-b")];
        let plan = Plan::prepare(next, true, &screens, |_| true).unwrap();
        let visible = screens.map(|s| RefCell::new(s.current.unwrap()));
        let mut disk = old.clone();
        let result = plan.execute(
            &old,
            |i| Some(visible[i].borrow().clone()),
            |s| {
                disk.clone_from(s);
                Ok(())
            },
            |i, url, _| {
                visible[i].replace(url.into());
                if i == 0 && url == "first" {
                    visible[1].replace("manual".into());
                }
                Ok(())
            },
        );
        assert_eq!(*visible[1].borrow(), "manual");
        assert_eq!(result, Err(DIFFERENT.into()));
        assert_eq!(*visible[0].borrow(), "winter-a");
        assert_eq!(disk, old);
    }

    #[test]
    fn a_rollback_cannot_overwrite_a_manual_picture() {
        let screens = [screen("a", "first"), screen("b", "second")];
        let plan = Plan::prepare(enabled(), false, &screens, |_| true).unwrap();
        let visible = screens.map(|s| RefCell::new(s.current.unwrap()));
        let mut disk = Settings::default();
        let result = plan.execute(
            &Settings::default(),
            |i| Some(visible[i].borrow().clone()),
            |s| {
                disk.clone_from(s);
                Ok(())
            },
            |i, url, _| {
                if i == 1 {
                    visible[0].replace("manual".into());
                    return Err("rejected".into());
                }
                visible[i].replace(url.into());
                Ok(())
            },
        );
        assert_eq!(*visible[0].borrow(), "manual");
        assert!(result.unwrap_err().starts_with("rejected"));
        assert!(!disk.wallpaper);
        assert_eq!(disk.wallpaper_before.get("a"), Some("first"));
        assert_eq!(disk.wallpaper_before.get("b"), None);
    }

    #[test]
    fn other_spaces_and_manual_changes_stay_pending_without_blocking_other_displays() {
        for other in ["first", "manual"] {
            let mut old = enabled();
            old.wallpaper_before.remember("a", "first", false);
            old.wallpaper_before.remember("b", "second", false);
            let mut next = old.clone();
            next.wallpaper = false;
            let plan = Plan::prepare(
                next,
                true,
                &[screen("a", other), screen("b", "winter-b")],
                |url| url == "second",
            )
            .unwrap();
            let mut disk = old.clone();
            let mut restored = Vec::new();
            plan.execute(
                &old,
                |i| Some([other, "winter-b"][i].into()),
                |s| {
                    disk = s.clone();
                    Ok(())
                },
                |i, url, ours| {
                    restored.push((i, url.to_owned(), ours));
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(restored, [(1, "second".into(), false)]);
            assert!(!disk.wallpaper);
            assert_eq!(disk.wallpaper_before.get("a"), Some("first"));
            assert_eq!(disk.wallpaper_before.get("b"), None);

            Plan::prepare(disk.clone(), false, &[screen("a", other)], |_| {
                panic!("checked another desktop")
            })
            .unwrap()
            .execute(
                &disk,
                |_| panic!("queried another desktop"),
                |_| panic!("rewrote unchanged settings"),
                |_, _, _| panic!("overwrote another desktop"),
            )
            .unwrap();

            Plan::prepare(disk.clone(), false, &[screen("a", "winter-a")], |_| true)
                .unwrap()
                .execute(
                    &disk.clone(),
                    |_| Some("winter-a".into()),
                    |s| {
                        disk = s.clone();
                        Ok(())
                    },
                    |i, url, ours| {
                        restored.push((i, url.to_owned(), ours));
                        Ok(())
                    },
                )
                .unwrap();
            assert_eq!(restored[1], (0, "first".into(), false));
            assert!(disk.wallpaper_before.0.is_empty());
        }
    }

    #[test]
    fn removal_only_restores_visible_mistle_desktops_with_a_record() {
        let mut old = enabled();
        for key in ["visible", "changed", "disconnected", "unknown"] {
            old.wallpaper_before
                .remember(key, &format!("private/{key}"), false);
        }
        let mut next = old.clone();
        next.wallpaper = false;
        let mut unknown = screen("unknown", "other");
        unknown.current = None;
        let displays = [
            screen("visible", "winter-a"),
            screen("changed", "my-new-picture"),
            screen("unrecorded", "winter-b"),
            unknown,
        ];
        let plan = Plan::prepare(next, true, &displays, |url| url == "private/visible").unwrap();
        let mut restored = Vec::new();
        let mut disk = old.clone();
        plan.execute(
            &old,
            |i| displays[i].current.clone(),
            |s| {
                disk.clone_from(s);
                Ok(())
            },
            |i, url, ours| {
                restored.push((i, url.to_owned(), ours));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(restored, [(0, "private/visible".into(), false)]);
        assert_eq!(
            disk.wallpaper_before.keys(),
            ["changed", "disconnected", "unknown"]
        );
    }

    #[test]
    fn a_pending_key_cannot_apply_a_scene_to_another_space_even_with_the_same_file() {
        let mut state = enabled();
        state.wallpaper_before.remember("a", "first", false);
        for current in ["manual", "first"] {
            assert_eq!(
                Plan::prepare(state.clone(), true, &[screen("a", current)], |_| true)
                    .err()
                    .as_deref(),
                Some(DIFFERENT)
            );
        }
    }

    #[test]
    fn turning_on_again_starts_from_the_picture_chosen_by_hand() {
        let mut old = Settings::default();
        old.wallpaper_before.remember("a", "first", false);
        for refused in [true, false] {
            let plan = {
                let mut next = old.clone();
                next.wallpaper = true;
                Plan::prepare(next, false, &[screen("a", "manual")], |_| true).unwrap()
            };
            let mut disk = old.clone();
            let result = plan.execute(
                &old,
                |_| Some("manual".into()),
                |s| {
                    disk = s.clone();
                    Ok(())
                },
                |_, _, _| {
                    if refused {
                        Err("refused".into())
                    } else {
                        Ok(())
                    }
                },
            );
            assert_eq!(result.is_err(), refused);
            if refused {
                assert_eq!(disk, old);
                continue;
            }
            assert_eq!(disk.wallpaper_before.get("a"), Some("manual"));
            assert_eq!(disk.wallpaper_before.keys(), ["a"]);

            // Off here, then in the Space where the wallpaper was left on the first time.
            for original in ["manual", "first"] {
                let mut next = disk.clone();
                next.wallpaper = false;
                let shown = [screen("a", "winter-a")];
                Plan::prepare(next, disk.wallpaper, &shown, |_| true)
                    .unwrap()
                    .execute(
                        &disk.clone(),
                        |_| Some("winter-a".into()),
                        |s| {
                            disk = s.clone();
                            Ok(())
                        },
                        |_, url, _| {
                            assert_eq!(url, original);
                            Ok(())
                        },
                    )
                    .unwrap();
            }
            assert!(disk.wallpaper_before.0.is_empty());
        }
    }

    #[test]
    fn a_missing_original_blocks_scene_changes_and_restoration() {
        let mut state = enabled();
        state.wallpaper_before.remember("a", "first", false);
        for on in [true, false] {
            state.wallpaper = on;
            assert_eq!(
                Plan::prepare(state.clone(), true, &[screen("a", "winter-a")], |url| url
                    != "first")
                .err()
                .as_deref(),
                Some(NO_BACKUP)
            );
        }
    }
}
