use super::*;
use effects_core::Window;

const BROWSER: Window = Window {
    id: 42,
    frame: Rect::new(8., -600., 384., 713.), // Two points above the Dock.
    seen: 0.,
};

fn crossing(reduced: bool, invitation: &[Window]) {
    let dock = Some(Rect::new(56., 115., 288., 29.));
    let setup = |windows: &[Window]| {
        let mut stage = Stage::new([400, 144], 1, 15, dock);
        stage.snow.set_reduce_motion(reduced);
        stage.draw(&[stage.pile(stage.dock_bed(6 * 256))]);
        stage.visit.start([400., 144.], dock, windows);
        assert!(stage.visit.running(), "invitation refused");
        stage
    };
    let mut clear = setup(&[]);
    let mut covered = setup(invitation);
    // At 15 fps the lantern is raised in both of these frames.
    let greeting = if reduced { 153 } else { 123 };
    let last = if reduced { greeting + 2 } else { 258 };
    // Advance both clocks every tick and submit just the sampled frames.
    for tick in 1..=last {
        for s in [&mut clear, &mut covered] {
            if s.visit.running() {
                advance_visit(&s.scene, &mut s.snow, &mut s.visit, dock, reduced);
            } else {
                apply_plow(&s.scene, &mut s.snow, None);
            }
        }
        // Pull the browser above the greeting so only the drag fade covers it.
        let mut window = BROWSER;
        window.seen = f64::from(tick) / 15.;
        if (1..=2).contains(&(tick - greeting)) {
            window.frame.y -= 56. * f64::from(tick - greeting);
        }
        let p = covered.snow.step(&[window], &[]);
        let sample = match tick {
            15 if !reduced => "entry gate",
            70 => "walk",
            t if t == greeting => {
                assert_eq!(p.boots[2..], [0.5, (DOCK + 1) as f32]);
                "greeting"
            }
            t if t == greeting + 2 => "drag",
            215 => "exit gate",
            243 => "flying star",
            258 => {
                assert!(!covered.visit.running());
                "lingering fir"
            }
            _ => {
                clear.snow.step(&[], &[]);
                continue;
            }
        };
        assert_eq!(p.rects, 2);
        assert_eq!(p.fade, if tick == greeting + 2 { 1. } else { 0. });
        clear.draw(&[]);
        assert!(covered.target.present(|texture| covered.scene.render(
            &covered.queue,
            texture,
            p,
            &[]
        )));
        let fence = covered.queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        let (width, reference) = clear.target.front_pixels();
        let (_, actual) = covered.target.front_pixels();
        let above_bed = 4 * width * 102;
        let opaque = |pixels: &[u8]| {
            pixels[..above_bed]
                .chunks_exact(4)
                .filter(|p| p[3] > 180)
                .count()
        };
        let minimum = if tick == 243 { 10 } else { 1000 };
        assert!(opaque(&reference) > minimum, "missing {sample}");
        assert!(
            actual == reference,
            "{sample}: {} of {} opaque pixels",
            opaque(&actual),
            opaque(&reference)
        );
    }
}

#[test]
fn invitation_and_star_path_stay_visible_over_the_browser() {
    crossing(false, &[BROWSER]);
}

#[test]
fn reduced_motion_stays_visible_when_a_browser_covers_the_visit() {
    crossing(true, &[]);
}
