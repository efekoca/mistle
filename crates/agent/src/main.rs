//! The always-on agent: snow over every screen, controlled from the menu bar.
//!
//! `--density <preset>` and `--wind <preset>` pick presets (0 = lightest, calmest) over the saved
//! ones; `--dock-support` turns Dock support on without asking for Accessibility, so it reads the
//! Dock exactly only where that is already granted. `--measure <warmup-secs> <measure-secs>
//! [report-path]` reports CPU and frame counters for the measured window, then exits; it neither
//! reads nor writes the settings, so a run depends only on its flags.

mod measure;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let measuring = args.iter().any(|a| a == "--measure");
    if let Some(i) = args.iter().position(|a| a == "--measure") {
        let secs = |n: usize| -> f64 {
            args.get(i + n)
                .and_then(|s| s.parse().ok())
                .expect("--measure <warmup-secs> <measure-secs> [report-path]")
        };
        measure::spawn(secs(1), secs(2), args.get(i + 3).cloned());
    }
    let path = (!measuring).then(platform_mac::settings_path);
    let mut settings = path
        .as_deref()
        .map(effects_core::Settings::load)
        .unwrap_or_default();
    let preset = |flag: &str, presets: usize| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1)?.parse().ok())
            .filter(|&p| p < presets)
    };
    if let Some(density) = preset("--density", effects_core::DENSITIES.len()) {
        settings.set_density(density);
    }
    if let Some(wind) = preset("--wind", effects_core::WINDS.len()) {
        settings.set_wind(wind);
    }
    settings.dock_support |= args.iter().any(|a| a == "--dock-support");
    platform_mac::run(platform_mac::Options {
        fps: 30.0,
        settings,
        path,
    });
}
