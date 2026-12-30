use super::*;

#[derive(Default)]
pub(super) struct Removed {
    saved: Vec<Saved>,
    material: Vec<(f64, f64)>,
    /// True for a whole-screen `clear()`, false to add back what broke.
    replace: bool,
    shatters: Vec<u64>,
    /// Broken by the pass still underway.
    plowing: bool,
}

impl Desks {
    /// Only the last vehicle leaving ends a pass. A blade can lose contact mid-run.
    pub fn finish_plow(&mut self) {
        for removed in self.removed.values_mut() {
            removed.plowing = false;
        }
    }

    pub(super) fn record_shatter_undo(&mut self, key: &str, shatter: ShatterUndo) {
        self.removed
            .retain(|_, removed| shatter.plowed && removed.plowing);
        let removed = self.removed.entry(key.to_owned()).or_default();
        removed.saved.push(shatter.saved);
        removed.material.extend(shatter.material);
        removed.shatters.push(shatter.shatter_id);
        removed.plowing = shatter.plowed;
    }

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
                        replace: true,
                        ..Removed::default()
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
                        replace: true,
                        ..Removed::default()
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
            return Err(tr("There’s no removal to undo.").into());
        }
        let (path, mut objects) = self
            .to_save()
            .ok_or(tr("Desktop positions can’t be saved right now."))?;
        let mut prepared = Vec::new();
        let mut restored = Snowballs::default();
        for (key, count) in counts {
            let Some((_, size)) = enabled.iter().find(|(k, _)| *k == key) else {
                continue;
            };
            let removed = &self.removed[&key];
            let add_balls: usize = removed.saved.iter().map(|s| s.radii.len()).sum();
            let existing = if removed.replace {
                if objects.screens.contains_key(&key) {
                    return Err(tr("These snowballs no longer fit on this display.").into());
                }
                Vec::new()
            } else if let Some((_, desk)) = self.desks.iter().find(|(k, _)| k == &key) {
                // While another ball is still in flight, `to_save()` reflects `before_drag`,
                // which still includes the shattered snowman.
                desk.saved()
            } else {
                objects.screens.get(&key).cloned().unwrap_or_default()
            };
            let existing_balls: usize = existing.iter().map(|s| s.radii.len()).sum();
            if removed.saved.iter().any(|s| s.radii.len() > STACK)
                || existing_balls + add_balls > BALLS
            {
                return Err(tr("These snowballs no longer fit on this display.").into());
            }
            let mut restored_saved = removed.saved.clone();
            if !removed.replace && !existing.is_empty() {
                let mut probe = Desk::new(size[0], size[1], &existing);
                for saved in &mut restored_saved {
                    let widest = saved.radii.iter().copied().fold(0.0, f64::max);
                    let height: f64 = saved.radii.iter().map(|r| 2.0 * r).sum();
                    let overlaps = probe
                        .objects
                        .iter()
                        .any(|o| (o.bottom().x - saved.x).abs() + 0.01 < o.widest() + widest);
                    if overlaps
                        && let Some([x, _]) = probe.spot(saved.x, widest, height, None, None, &[])
                    {
                        saved.x = x;
                    }
                    probe.place(vec![Ball::new(saved.x, widest)]);
                }
            }
            let mut desk = Desk::new(size[0], size[1], &restored_saved);
            for (ball, &(seed, spin)) in desk
                .objects
                .iter_mut()
                .flat_map(|o| &mut o.balls)
                .zip(&removed.material)
            {
                ball.seed = seed;
                ball.spin = spin;
            }
            let mut merged = existing;
            merged.extend(desk.saved());
            objects.screens.insert(key.clone(), merged);
            let shatters = removed.shatters.clone();
            prepared.push((key, *size, desk, removed.replace, shatters));
            restored.loose += count.loose;
            restored.snowmen += count.snowmen;
        }
        if prepared.is_empty() {
            return Err(tr("Reconnect or turn on a display with removed snowballs first.").into());
        }
        save((path, objects))?;
        for (key, size, restored, replace, shatters) in prepared {
            self.desk(&key, size, |desk| {
                if replace {
                    desk.objects = restored.objects;
                    desk.next_id = desk.next_id.max(restored.next_id);
                } else {
                    for mut object in restored.objects {
                        object.id = desk.next_id;
                        desk.next_id += 1;
                        desk.objects.push(object);
                    }
                    desk.undone_shatters.extend(shatters);
                    desk.before_drag = None;
                }
                desk.check_support = true;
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
    fn undo_makes_room_for_a_dock_that_arrived_while_the_ball_was_gone() {
        let mut desks = desks();
        desks.clear(SnowballScope::All);
        let dock = Some(Rect::new(505., 420., 240., 80.));
        desks.desk("A", SIZE, |d| d.step_on_desktop(0., dock, &[]));
        undo(&mut desks, "A");
        desks.desk("A", SIZE, |d| {
            d.step_on_desktop(1. / 30., dock, &[]);
            assert_eq!(d.balls().find(|b| b.r == 12.).unwrap().x, 493.);
        });
    }

    #[test]
    fn undo_while_paused_does_not_leave_a_survivor_on_a_missing_dock() {
        let mut desks = desks();
        desks.desk("A", SIZE, |d| {
            d.step_on_desktop(0., Some(Rect::new(200., 420., 500., 80.)), &[]);
            d.plow(
                Some(Blade {
                    path: [288., 303.],
                    on_dock: true,
                }),
                1. / 30.,
            );
        });
        assert_eq!(undo(&mut desks, "A").loose, 1);
        desks.desk("A", SIZE, |d| {
            for _ in 0..60 {
                d.step_on_desktop(1. / 30., None, &[]);
            }
            assert_eq!(d.balls().find(|b| b.x == 500.).unwrap().y, 488.);
        });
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
                    assert!(
                        d.finish_clump(d.clump([200., 500.], 1., SNOWBALL_AREA * 2., None), 0.)
                    );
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

    #[test]
    fn shattering_a_snowman_is_undoable_and_restores_material_alongside_other_balls() {
        let mut desks = desks();
        let before = desks.to_save().unwrap();
        let shattered_id = desks.desk("A", SIZE, |d| {
            let base = d.balls().next().unwrap();
            assert!(d.grab([base.x, base.y], 0.0));
            d.drag([base.x, base.y - 240.0], 0.1);
            d.release(0.5);
            let mut id = None;
            for _ in 0..120 {
                d.step_on_desktop(1.0 / 60.0, None, &[]);
                if let Some(ev) = d.take_shatters().into_iter().next() {
                    id = Some(ev.id);
                    break;
                }
            }
            id.expect("snowman shattered")
        });

        let counts = desks.undo_counts();
        assert_eq!(
            counts["A"],
            Snowballs {
                loose: 0,
                snowmen: 1
            }
        );
        // Loose balls on screen A stay intact while the snowman is gone.
        assert_eq!(desks.desk("A", SIZE, |d| d.snowballs().loose), 2);
        assert_eq!(desks.desk("A", SIZE, |d| d.snowballs().snowmen), 0);

        // A failed save keeps both desktop and undo state unchanged.
        assert_eq!(
            desks.undo_removal(&[("A".into(), SIZE)], |_| Err("disk full".into())),
            Err("disk full".into())
        );
        assert_eq!(desks.undo_counts(), counts);

        // Successful undo restores the snowman with exact material and signals shatter cleanup.
        let restored = undo(&mut desks, "A");
        assert_eq!(
            restored,
            Snowballs {
                loose: 0,
                snowmen: 1
            }
        );
        assert!(desks.undo_counts().is_empty());
        let (undone, seed_spin, heads) = desks.desk("A", SIZE, |d| {
            let head = d.balls().last().unwrap();
            (
                d.take_undone_shatters(),
                (head.seed(), head.spin),
                d.snowman_heads(),
            )
        });
        assert_eq!(undone, vec![shattered_id]);
        assert_eq!(seed_spin, (0.87, 1.72));
        assert_ne!(heads, 0);
        assert_eq!(
            desks.desk("A", SIZE, |d| d.snowballs()),
            Snowballs {
                loose: 2,
                snowmen: 1
            }
        );
        // Same balls as before (order of objects may differ because snowman was appended).
        let mut after_a = desks.to_save().unwrap().1.screens["A"].clone();
        let mut before_a = before.1.screens["A"].clone();
        after_a.sort_by(|a, b| a.x.total_cmp(&b.x));
        before_a.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(after_a, before_a);
    }

    #[test]
    fn a_broken_snowball_comes_back_where_it_was_picked_up() {
        let mut desks = desks();
        let before = desks.to_save().unwrap();
        desks.desk("A", SIZE, |d| {
            let ball = d.balls().last().unwrap();
            assert_eq!(ball.x, 500.0);
            assert!(d.grab([ball.x, ball.y], 0.0));
            d.drag([600.0, ball.y - 300.0], 0.1);
            d.release(0.5);
            for _ in 0..60 {
                d.step_on_desktop(1.0 / 60.0, None, &[]);
            }
            assert_eq!(d.take_shatters().len(), 1);
            assert_eq!(d.snowballs().loose, 1);
        });
        let ball = Snowballs {
            loose: 1,
            snowmen: 0,
        };
        assert_eq!(desks.undo_counts()["A"], ball);
        assert_eq!(undo(&mut desks, "A"), ball);
        assert_eq!(desks.to_save().unwrap(), before);
    }

    #[test]
    fn editing_after_shatter_cancels_undo_and_split_undo_avoids_overlap() {
        let mut desks = desks();
        // Shatter the top two balls split off from the 3-ball snowman at x=80.
        desks.desk("A", SIZE, |d| {
            let mid = d.balls().nth(1).unwrap();
            assert!(d.grab([mid.x, mid.y], 0.0));
            d.drag([mid.x + 120.0, mid.y - 250.0], 0.1);
            d.release(0.5);
            for _ in 0..120 {
                d.step_on_desktop(1.0 / 60.0, None, &[]);
                if !d.take_shatters().is_empty() {
                    break;
                }
            }
        });
        assert_eq!(desks.undo_counts()["A"].snowmen, 1);
        undo(&mut desks, "A");
        // The restored 2-ball snowman must not overlap the base ball left at x=80.
        let xs: Vec<(f64, f64)> = desks.desk("A", SIZE, |d| {
            d.objects
                .iter()
                .map(|o| (o.bottom().x, o.widest()))
                .collect()
        });
        for i in 0..xs.len() {
            for j in (i + 1)..xs.len() {
                assert!(
                    (xs[i].0 - xs[j].0).abs() + 0.05 >= xs[i].1 + xs[j].1,
                    "restored objects overlap: {xs:?}"
                );
            }
        }

        // Shatter again, then make a new snowball -> cancels undo.
        desks.desk("A", SIZE, |d| {
            let base = d
                .objects
                .iter()
                .find(|o| o.balls.len() >= 2)
                .unwrap()
                .bottom();
            assert!(d.grab([base.x, base.y], 0.0));
            d.drag([base.x, base.y - 250.0], 0.1);
            d.release(0.5);
            for _ in 0..120 {
                d.step_on_desktop(1.0 / 60.0, None, &[]);
                if !d.take_shatters().is_empty() {
                    break;
                }
            }
        });
        assert_eq!(desks.undo_counts()["A"].snowmen, 1);
        desks.desk("A", SIZE, |d| {
            d.make_snowball(700.0, None, &[], true).unwrap();
        });
        assert!(desks.undo_counts().is_empty());
    }

    fn shatter_while_other_flies(desks: &mut Desks, flyer_x: f64) {
        desks.desk("A", SIZE, |d| {
            // Throw a loose ball upward so it stays airborne past the snowman's shatter.
            let flyer = d.balls().find(|b| b.x == flyer_x).unwrap();
            assert!(d.grab([flyer.x, flyer.y], 0.0));
            d.drag([flyer.x, 120.0], 0.01);
            d.drag([flyer.x, 60.0], 0.05);
            d.release(0.05);

            // Drop the snowman from shatter height while the loose ball is still in flight.
            let base = d.balls().next().unwrap();
            assert!(d.grab([base.x, base.y], 0.1));
            d.drag([base.x, base.y - 240.0], 0.2);
            d.release(0.6);

            let mut shattered = false;
            for _ in 0..120 {
                d.step_on_desktop(1.0 / 60.0, None, &[]);
                if !d.take_shatters().is_empty() {
                    shattered = true;
                    break;
                }
            }
            assert!(shattered, "snowman must shatter");
            assert!(d.has_flights(), "other ball must still be in flight");
        });
    }

    #[test]
    fn undoing_a_shatter_while_another_ball_is_flying_does_not_duplicate_the_snowman() {
        let mut desks = desks();
        shatter_while_other_flies(&mut desks, 500.0);
        let mut saved_a = Vec::new();
        let restored = desks
            .undo_removal(&[("A".into(), SIZE)], |(_, objects)| {
                saved_a = objects.screens["A"].clone();
                Ok(())
            })
            .unwrap();
        assert_eq!(restored.snowmen, 1);
        assert_eq!(
            saved_a.iter().filter(|s| s.radii.len() >= 2).count(),
            1,
            "snowman written twice: {saved_a:?}"
        );
        assert_eq!(
            saved_a.iter().map(|s| s.radii.len()).sum::<usize>(),
            5,
            "{saved_a:?}"
        );
        let after_undo = desks.to_save().unwrap().1.screens["A"].clone();
        assert_eq!(after_undo.iter().filter(|s| s.radii.len() >= 2).count(), 1);
        assert_eq!(after_undo.iter().map(|s| s.radii.len()).sum::<usize>(), 5);
    }

    #[test]
    fn undoing_a_shatter_while_another_ball_is_flying_still_fits_at_ball_cap() {
        let mut full_screen = vec![Saved {
            x: 80.0,
            radii: vec![20.0, 14.0, 8.0],
        }];
        for k in 0..(BALLS - 3) {
            full_screen.push(Saved {
                x: 150.0 + k as f64 * 28.0,
                radii: vec![8.0],
            });
        }
        let mut full = Desks {
            path: Some("objects.json".into()),
            kept: Objects {
                screens: BTreeMap::from([("A".into(), full_screen)]),
                ..Objects::default()
            },
            ..Desks::default()
        };
        let last_x = 150.0 + (BALLS - 4) as f64 * 28.0;
        shatter_while_other_flies(&mut full, last_x);
        let mut saved_full = Vec::new();
        let restored = full
            .undo_removal(&[("A".into(), SIZE)], |(_, objects)| {
                saved_full = objects.screens["A"].clone();
                Ok(())
            })
            .expect("shattered snowman must still fit back into a full screen");
        assert_eq!(restored.snowmen, 1);
        assert_eq!(
            saved_full.iter().map(|s| s.radii.len()).sum::<usize>(),
            BALLS
        );
        assert_eq!(saved_full.iter().filter(|s| s.radii.len() >= 2).count(), 1);
    }
}
