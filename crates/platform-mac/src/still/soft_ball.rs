use super::*;

const R: f64 = 48.;
const W: f64 = 320.;
const H: f64 = 240.;

fn single() -> Desk {
    Desk::new(
        W,
        H,
        &[Saved {
            x: 96.,
            radii: vec![R],
        }],
    )
}

fn draw(desk: &Desk, dock: Option<Rect>) -> Image {
    render_with(
        W as f32,
        H as f32,
        1,
        |_, snow| {
            snow.set_dock(dock);
            snow.set_objects(desk.balls(), None);
        },
        |_| vec![],
        |_| vec![],
        |_, p| p.count = 0,
    )
}

#[test]
fn a_snowball_settles_into_a_contact_patch_on_either_surface() {
    for dock in [None, Some(Rect::new(16., 190., 288., 50.))] {
        let mut desk = single();
        let floor = dock.map_or(H, |d| d.y);
        desk.step_on_desktop(1. / 60., dock, &[]);
        let image = draw(&desk, dock);
        let top = image.opaque_from(96., floor - 2. * R - 4., floor).unwrap();
        let foot = image.covered(Rect::new(36., floor - 0.5, 120., 0.5), 128) as f64 / SCALE;
        eprintln!("floor={floor} height={} foot={foot}", floor - top);
        assert!(
            (89.0..95.0).contains(&(floor - top)),
            "unloaded sphere height {}",
            floor - top
        );
        assert!(foot >= 16., "only {foot} pt of contact");
        if dock.is_some() {
            assert_eq!(image.covered(Rect::new(36., floor, 120., H - floor), 66), 0);
        }
    }
}
