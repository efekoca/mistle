use super::*;

#[derive(Default)]
pub(super) struct Removed {
    saved: Vec<Saved>,
    material: Vec<(f64, f64)>,
}

impl Desks {
    /// Apply a removal that has already been saved, without queuing a second write.
    pub fn clear(&mut self, scope: SnowballScope<'_>) {
        self.removed.clear();
        self.kept.screens.retain(|key, saved| {
            if !scope.includes(key) {
                return true;
            }
            if saved.iter().any(|s| !s.radii.is_empty()) {
                self.removed.insert(
                    key.clone(),
                    Removed {
                        saved: std::mem::take(saved),
                        material: Vec::new(),
                    },
                );
            }
            false
        });
        for (key, desk) in &mut self.desks {
            if scope.includes(key) && !desk.objects.is_empty() {
                self.removed.insert(
                    key.clone(),
                    Removed {
                        saved: desk.saved(),
                        material: desk.balls().map(|b| (b.seed, b.spin)).collect(),
                    },
                );
                desk.clear();
                desk.unsaved = false;
                desk.snowballs_edited = false;
            }
        }
    }

    pub fn forget_removal(&mut self) {
        self.removed.clear();
    }

    /// Check on an action or a state read, never in the render loop. A partially restored
    /// screen still invalidates the remaining copy when edited.
    pub fn discard_edited_removal(&mut self) -> bool {
        if !self.removed.is_empty()
            && self
                .desks
                .iter()
                .any(|(key, d)| d.snowballs_edited && self.removed.contains_key(key))
        {
            self.forget_removal();
            return true;
        }
        false
    }

    pub fn undo_counts(&mut self) -> BTreeMap<String, Snowballs> {
        self.discard_edited_removal();
        self.removed
            .iter()
            .filter_map(|(key, removed)| {
                let mut counts = Snowballs::default();
                count_saved(&removed.saved, &mut counts);
                (counts != Snowballs::default()).then(|| (key.clone(), counts))
            })
            .collect()
    }

    pub fn undo_removal(
        &mut self,
        enabled: &[(String, [f64; 2])],
        save: impl FnOnce((PathBuf, Objects)) -> Result<(), String>,
    ) -> Result<Snowballs, String> {
        let counts = self.undo_counts();
        if counts.is_empty() {
            return Err("There’s no removal to undo.".into());
        }
        let (path, mut objects) = self
            .to_save()
            .ok_or("Desktop positions can’t be saved right now.")?;
        let mut prepared = Vec::new();
        let mut restored = Snowballs::default();
        for (key, count) in counts {
            let Some((_, size)) = enabled.iter().find(|(k, _)| *k == key) else {
                continue;
            };
            let removed = &self.removed[&key];
            if objects.screens.contains_key(&key)
                || removed.saved.iter().any(|s| s.radii.len() > STACK)
                || removed.saved.iter().map(|s| s.radii.len()).sum::<usize>() > BALLS
            {
                return Err("These snowballs no longer fit on this display.".into());
            }
            let mut desk = Desk::new(size[0], size[1], &removed.saved);
            for (ball, &(seed, spin)) in desk
                .objects
                .iter_mut()
                .flat_map(|o| &mut o.balls)
                .zip(&removed.material)
            {
                ball.seed = seed;
                ball.spin = spin;
            }
            objects.screens.insert(key.clone(), desk.saved());
            prepared.push((key, *size, desk));
            restored.loose += count.loose;
            restored.snowmen += count.snowmen;
        }
        if prepared.is_empty() {
            return Err("Reconnect or turn on a display with removed snowballs first.".into());
        }
        save((path, objects))?;
        for (key, size, restored) in prepared {
            self.desk(&key, size, |desk| {
                desk.objects = restored.objects;
                desk.next_id = desk.next_id.max(restored.next_id);
                desk.last_dock = None;
                desk.snowballs_edited = false;
            });
            self.removed.insert(key, Removed::default());
        }
        if self.removed.values().all(|r| r.saved.is_empty()) {
            self.forget_removal();
        }
        Ok(restored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f64; 2] = [800., 500.];

    fn desks() -> Desks {
        let mut desks = Desks {
            path: Some("objects.json".into()),
            kept: serde_json::from_str(r#"{
                "screens":{"A":[{"x":80,"radii":[20,14,8]},{"x":300,"radii":[8]},{"x":500,"radii":[12]}],
                           "B":[{"x":210,"radii":[15]}]},
                "tree_x":{"A":280,"B":230},"tree_y":{"A":240}
            }"#).unwrap(),
            ..Desks::default()
        };
        desks.desk("A", SIZE, |d| {
            let ball = &mut d.objects[0].balls[2];
            ball.seed = 0.87;
            ball.spin = 1.72;
        });
        desks
    }

    fn undo(desks: &mut Desks, key: &str) -> Snowballs {
        desks
            .undo_removal(&[(key.into(), SIZE)], |_| Ok(()))
            .unwrap()
    }

    #[test]
    fn undo_restores_material_stacks_and_layout_only_on_enabled_screens() {
        let mut desks = desks();
        let before = desks.to_save().unwrap();
        desks.clear(SnowballScope::All);
        let counts = desks.undo_counts();
        assert_eq!(
            counts["A"],
            Snowballs {
                loose: 2,
                snowmen: 1
            }
        );
        assert_eq!(counts["B"].loose, 1);
        assert!(
            desks
                .undo_removal(&[("C".into(), SIZE)], |_| panic!())
                .is_err()
        );
        assert_eq!(undo(&mut desks, "A"), counts["A"]);
        assert_eq!(desks.undo_counts().len(), 1);
        assert_eq!(
            desks.desk("A", SIZE, |d| {
                let ball = d.balls().nth(2).unwrap();
                (ball.seed(), ball.spin)
            }),
            (0.87, 1.72)
        );
        assert!(!desks.to_save().unwrap().1.screens.contains_key("B"));
        desks
            .undo_removal(&[("A".into(), SIZE), ("B".into(), SIZE)], |pending| {
                assert_eq!(pending, before);
                Ok(())
            })
            .unwrap();
        assert_eq!(desks.to_save().unwrap(), before);
        assert!(desks.undo_counts().is_empty());
    }

    #[test]
    fn only_a_successful_removal_replaces_the_previous_copy() {
        let mut desks = desks();
        desks.clear(SnowballScope::Screen("A"));
        assert!(
            SnowballScope::Screen("A")
                .prepare_removal(&desks, None)
                .is_err()
        );
        desks.desk("B", SIZE, |d| d.add(400.));
        assert!(desks.undo_counts().contains_key("A"));
        desks.clear(SnowballScope::Screen("B"));
        assert!(!desks.undo_counts().contains_key("A"));
        assert_eq!(undo(&mut desks, "B").loose, 2);
        assert_eq!(desks.snowballs().loose, 2);
    }

    #[test]
    fn a_failed_save_keeps_both_the_desktop_and_the_copy_unchanged() {
        let mut desks = desks();
        let before = desks.to_save().unwrap();
        desks.clear(SnowballScope::Screen("A"));
        let cleared = desks.to_save().unwrap();
        let counts = desks.undo_counts();
        let result = desks.undo_removal(&[("A".into(), SIZE)], |pending| {
            assert_eq!(pending, before);
            Err("disk full".into())
        });
        assert_eq!(result, Err("disk full".into()));
        assert_eq!(desks.to_save().unwrap(), cleared);
        assert_eq!(desks.undo_counts(), counts);
        undo(&mut desks, "A");
        assert_eq!(desks.to_save().unwrap(), before);
    }

    #[test]
    fn a_make_or_gather_on_one_affected_desk_cancels_the_whole_undo() {
        for gather in [false, true] {
            let mut desks = desks();
            desks.clear(SnowballScope::All);
            desks.desk("B", SIZE, |d| {
                if gather {
                    assert!(d.finish_clump(d.clump(200., 500., SNOWBALL_AREA * 2., None)));
                } else {
                    d.make_snowball(200., None, &[], true).unwrap();
                }
            });
            assert!(
                desks
                    .undo_removal(&[("A".into(), SIZE)], |_| panic!())
                    .is_err()
            );
            assert!(desks.undo_counts().is_empty());
            assert_eq!(desks.snowballs().loose, 1);
        }
    }

    #[test]
    fn editing_a_restored_screen_invalidates_the_rest_of_the_copy() {
        for edit in ["stack", "separate", "drag", "reset"] {
            let mut desks = desks();
            desks.clear(SnowballScope::All);
            undo(&mut desks, "A");
            assert_eq!(desks.undo_counts()["B"].loose, 1);
            match edit {
                "reset" => desks.reset_tree_positions(),
                _ => desks.desk("A", SIZE, |d| match edit {
                    "stack" => d.stack_snowballs(None, &[]).unwrap(),
                    "separate" => d.separate_snowman(None, &[]).unwrap(),
                    _ => {
                        assert!(d.grab([300., 492.], 0.));
                        d.drag([310., 492.], 0.1);
                    }
                }),
            }
            assert!(desks.undo_counts().is_empty(), "{edit}");
        }
    }

    #[test]
    fn applying_a_recipe_or_changing_a_snowman_cancels_undo_but_a_preview_does_not() {
        use crate::ipc::Command;
        let code = crate::recipe::Recipe::of(&crate::Settings::default()).code();
        assert!(!Command::PreviewRecipe { code: code.clone() }.invalidates_snowball_undo());
        assert!(Command::ApplyRecipe { code }.invalidates_snowball_undo());
        assert!(
            Command::SetSnowmanStyle {
                style: crate::SnowmanStyle::Plain
            }
            .invalidates_snowball_undo()
        );
        assert!(
            !Command::SetScreen {
                key: "A".into(),
                on: false
            }
            .invalidates_snowball_undo()
        );
    }

    #[test]
    fn undo_checks_the_cap_before_saving_even_for_an_unseen_screen() {
        for balls in [BALLS, BALLS + 1] {
            let mut desks = desks();
            desks.kept.screens.insert(
                "B".into(),
                vec![
                    Saved {
                        x: 100.,
                        radii: vec![8.]
                    };
                    balls
                ],
            );
            desks.clear(SnowballScope::Screen("B"));
            if balls == BALLS {
                assert_eq!(undo(&mut desks, "B").loose as usize, BALLS);
                assert!(!desks.desk("B", SIZE, |d| d.add(150.)));
            } else {
                assert!(
                    desks
                        .undo_removal(&[("B".into(), SIZE)], |_| panic!())
                        .is_err()
                );
            }
        }
    }
}
