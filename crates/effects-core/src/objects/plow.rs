//! The snowplow breaks what stands in its lane into the snow it pushes.
use super::*;

/// How far before a ball's centre the blade bites, as a share of its radius.
pub const BITE: f64 = 0.6;

/// The snowplow's cutting edge, on its way from x to x along the Dock or the floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blade {
    pub path: [f64; 2],
    pub on_dock: bool,
}

impl Desk {
    /// Moves the blade for `dt` seconds. `None` while it is off the ground.
    pub fn plow(&mut self, blade: Option<Blade>, dt: f64) {
        let Some(Blade { path, on_dock }) = blade else {
            return;
        };
        let dock = shelf(self.last_dock, self.floor).filter(|_| on_dock);
        if on_dock && dock.is_none() {
            return;
        }
        let ground = dock.map_or(self.floor, |d| d.y);
        let [from, tip] = path;
        while let Some(i) = self.objects.iter().position(|o| {
            let b = o.bottom();
            let stands = (b.y + b.r - ground).abs() < 0.5 && o.flight.is_none_or(|f| f.rolling);
            stands
                && b.x - BITE * b.r <= tip
                && b.x + b.r > from
                && !self.holding_balls(o.id)
                && self.grasp_id() != Some(o.id)
        }) {
            let object = &self.objects[i];
            let speed = (tip - from) / dt;
            let b = object.bottom();
            let x = b.x.max(from + BITE * b.r);
            let impact = ShatterImpact {
                t: ((x - BITE * b.r - from) / speed).clamp(0., dt),
                x,
                vx: speed,
                vy: 0.,
                speed,
                surface: if on_dock {
                    ShatterSurface::Dock
                } else {
                    ShatterSurface::Floor
                },
                surface_y: ground,
                rank: 0,
                plowed: true,
            };
            let place = Flight {
                origin_x: object.kept_x(),
                ..Flight::default()
            };
            self.shatter(i, impact, dt, place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCK: Rect = Rect::new(200., 400., 500., 60.);
    const DT: f64 = 1. / 60.;
    const SPEED: f64 = 150.;

    fn saved(x: f64, radii: &[f64]) -> Saved {
        Saved {
            x,
            radii: radii.to_vec(),
        }
    }

    fn desk(objects: &[Saved], dock: Option<Rect>) -> Desk {
        let mut d = Desk::new(800., 460., objects);
        d.step_on_desktop(DT, dock, &[]);
        d
    }

    /// Drives from `left` to `right`; returns what breaks, and where the tip was by then.
    fn pass(d: &mut Desk, on_dock: bool, [left, right]: [f64; 2]) -> Vec<(ShatterEvent, f64)> {
        let mut broken = Vec::new();
        let mut at = left;
        while at < right {
            let path = [at, at + SPEED * DT];
            d.plow(Some(Blade { path, on_dock }), DT);
            let to_save = d.step_on_desktop(DT, d.last_dock, &[]);
            let events = d.take_shatters();
            assert_eq!(to_save, !events.is_empty());
            broken.extend(events.into_iter().map(|e| (e, path[1])));
            at = path[1];
        }
        d.plow(None, DT);
        broken
    }

    #[test]
    fn the_blade_breaks_snowmen_and_balls_on_its_own_lane_as_it_reaches_them() {
        let objects = [
            saved(100., &[20., 14., 9.]),
            saved(300., &[9.]),
            saved(500., &[24., 16.]),
        ];
        let mut d = desk(&objects, Some(DOCK));
        let broken = pass(&mut d, true, [200., 716.]);
        let of = |(e, tip): &(ShatterEvent, f64)| {
            assert!(e.plowed && e.surface == ShatterSurface::Dock && e.surface_y == 400.);
            assert!((e.velocity[0] - SPEED).abs() < 1e-6 && e.velocity[1] == 0.);
            let r = e.balls[0].r;
            let ahead = e.impact_x + SPEED * e.remaining_dt - tip;
            assert!((ahead - BITE * r).abs() < 1e-6, "{ahead} for {r}");
            (e.impact_x, e.balls.len())
        };
        assert_eq!(
            broken.iter().map(of).collect::<Vec<_>>(),
            [(300., 1), (500., 2)]
        );
        assert_eq!(d.saved(), [saved(100., &[20., 14., 9.])]);
        assert_eq!(pass(&mut d, false, [0., 800.]).len(), 1);
        assert_eq!(d.count(), 0);
    }

    #[test]
    fn the_plow_leaves_what_the_user_holds_or_what_is_in_the_air() {
        for release in [false, true] {
            let mut d = desk(&[saved(400., &[20., 14.])], None);
            let b = d.balls().next().unwrap();
            assert!(d.grab([b.x, b.y], 0.));
            d.drag([b.x, b.y - f64::from(release) * 150.], 0.1);
            if release {
                d.release(0.5);
            }
            let path = [380., 390.];
            let on_dock = false;
            d.plow(Some(Blade { path, on_dock }), DT);
            assert!(d.take_shatters().is_empty());
            assert_eq!(d.count(), 2);
        }
    }

    #[test]
    fn one_dropped_onto_the_blade_breaks_ahead_of_it() {
        let mut d = desk(&[saved(400., &[20., 14.])], None);
        let path = [410., 412.5];
        let on_dock = false;
        d.plow(Some(Blade { path, on_dock }), DT);
        let e = &d.take_shatters()[0];
        assert_eq!((e.impact_x, e.remaining_dt), (422., DT));
        assert!(e.balls.iter().all(|b| b.x == 422.));
    }

    /// One run over every one of `displays`, the second a moment behind the first.
    fn run(desks: &mut Desks, displays: &[(String, [f64; 2])]) {
        for step in 0..=90 {
            for (i, (key, size)) in displays.iter().enumerate() {
                let path = [0., 10.].map(|x| x + 10. * f64::from(step - 5 * i as i32));
                let blade = (0. ..800.).contains(&path[0]).then_some(Blade {
                    path,
                    on_dock: false,
                });
                desks.desk(key, *size, |d| {
                    d.plow(blade, DT);
                    d.step_on_desktop(DT, None, &[]);
                    d.take_shatters();
                });
            }
        }
        desks.finish_plow();
    }

    #[test]
    fn undo_finds_separate_places_around_a_ball_held_over_the_blade() {
        let mut desks = Desks {
            path: Some("objects.json".into()),
            ..Desks::default()
        };
        let size = [800., 460.];
        let displays = [("A".into(), size)];
        desks.kept.screens.insert(
            "A".into(),
            vec![saved(108., &[8.]), saved(126., &[8.]), saved(300., &[20.])],
        );
        desks.desk("A", size, |d| {
            assert!(d.grab([300., 440.], 0.));
            d.drag([100., 410.], 0.1);
        });
        run(&mut desks, &displays);
        desks.desk("A", size, |d| {
            d.release(1.);
            for _ in 0..30 {
                d.step_on_desktop(DT, None, &[]);
            }
        });
        desks.undo_removal(&displays, |_| Ok(())).unwrap();
        let saved = &desks.to_save().unwrap().1.screens["A"];
        assert!((saved[1].x - saved[2].x).abs() >= 16., "{saved:?}");
    }

    #[test]
    fn undo_brings_back_all_that_one_run_broke() {
        let objects = [
            saved(150., &[20., 14., 9.]),
            saved(300., &[9.]),
            saved(500., &[24., 16.]),
        ];
        let mut desks = Desks {
            path: Some("objects.json".into()),
            ..Desks::default()
        };
        let size = [800., 460.];
        let displays = ["A", "B"].map(|key| (key.to_owned(), size));
        for (key, _) in &displays {
            desks.kept.screens.insert(key.clone(), objects.to_vec());
        }
        for _ in 0..2 {
            // A run over empty lanes leaves the last one's undo alone.
            for _ in 0..2 {
                run(&mut desks, &displays);
            }
            assert_eq!(desks.to_save().unwrap().1.screens.len(), 0);
            for (key, _) in &displays {
                let counts = desks.undo_counts()[key];
                assert_eq!((counts.loose, counts.snowmen), (1, 2));
            }
            desks.undo_removal(&displays, |_| Ok(())).unwrap();
            for (key, _) in &displays {
                assert_eq!(desks.desk(key, size, |d| d.take_undone_shatters().len()), 3);
                assert_eq!(desks.to_save().unwrap().1.screens[key], objects);
            }
        }
    }

    #[test]
    fn unplugging_the_only_display_mid_pass_ends_its_run() {
        let mut desks = Desks::default();
        let size = [800., 460.];
        desks.desk("A", size, |d| {
            d.add(100.);
            d.plow(
                Some(Blade {
                    path: [90., 110.],
                    on_dock: false,
                }),
                DT,
            );
        });
        assert_eq!(desks.undo_counts()["A"].loose, 1);
        desks.finish_plow();
        desks.desk("B", size, |d| d.add(400.));
        run(&mut desks, &[("B".into(), size)]);
        let left = desks.undo_counts();
        assert_eq!(left["B"].loose, 1);
        assert!(!left.contains_key("A"));
    }

    #[test]
    fn undo_leaves_out_what_an_earlier_run_broke_on_another_display() {
        let mut desks = Desks {
            path: Some("objects.json".into()),
            ..Desks::default()
        };
        let size = [800., 460.];
        let displays = ["A", "B"].map(|key| (key.to_owned(), size));
        for (key, _) in &displays {
            assert!(desks.desk(key, size, |d| d.add(400.)));
            run(&mut desks, &displays);
            assert_eq!(desks.undo_counts().keys().collect::<Vec<_>>(), [key]);
        }
        // One display is unplugged while the snowplow is on it.
        let blade = Blade {
            path: [0., 10.],
            on_dock: false,
        };
        desks.desk("A", size, |d| d.plow(Some(blade), DT));
        desks.finish_plow();
        for _ in 0..2 {
            assert!(desks.desk("B", size, |d| d.add(400.)));
            run(&mut desks, &displays[1..]);
            assert_eq!(desks.undo_counts()["B"].loose, 1);
        }
    }
}
