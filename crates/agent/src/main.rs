//! The always-on agent: snow over every screen, controlled from the menu bar.
//!
//! `--density <preset>` and `--wind <preset>` pick presets (0 = lightest, calmest) over the saved
//! ones. `--fps <15|20|30|60>` overrides the saved frame rate. `--dock-support` turns Dock support on
//! without asking for Accessibility. The exact Dock position needs an existing grant.
//! `--measure <warmup-secs> <measure-secs> [report-path]` reports CPU and frame counters for the
//! measured window, then exits. A measurement uses only its flags and leaves saved settings alone.
//! Add `--cat <ginger|grey|black|white>` to include a cat in the measurement.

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
        let report = args.get(i + 3).filter(|s| !s.starts_with("--")).cloned();
        measure::spawn(secs(1), secs(2), report);
    }
    let path = (!measuring).then(platform_mac::settings_path);
    let mut settings = path
        .as_deref()
        .map(effects_core::Settings::load)
        .unwrap_or_default();
    overrides(&args, &mut settings);
    platform_mac::run(platform_mac::Options { settings, path });
}

fn overrides(args: &[String], settings: &mut effects_core::Settings) {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    if args.iter().any(|s| s == "--measure") && args.iter().any(|s| s == "--cat") {
        let coat = value("--cat")
            .and_then(|s| effects_core::CatCoat::try_from(s.clone()).ok())
            .expect("--cat <ginger|grey|black|white>");
        settings.cat_enabled = Some(true);
        settings.cat_coat = Some(coat);
    }
    let preset = |flag: &str, presets: usize| value(flag)?.parse().ok().filter(|&p| p < presets);
    if let Some(density) = preset("--density", effects_core::DENSITIES.len()) {
        settings.set_density(density);
    }
    if let Some(wind) = preset("--wind", effects_core::WINDS.len()) {
        settings.set_wind(wind);
    }
    if let Some(fps) = value("--fps")
        .and_then(|s| s.parse().ok())
        .filter(|fps| effects_core::FRAME_RATES.contains(fps))
    {
        settings.set_fps(fps);
    }
    settings.dock_support |= args.iter().any(|a| a == "--dock-support");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_cat_is_opt_in_and_uses_the_requested_coat() {
        let mut settings = effects_core::Settings::default();
        overrides(&["--measure".into(), "0".into(), "1".into()], &mut settings);
        assert!(!settings.cat_enabled());
        for name in ["ginger", "grey", "black", "white"] {
            overrides(
                &["--measure", "0", "1", "--cat", name].map(String::from),
                &mut settings,
            );
            assert!(settings.cat_enabled());
            assert_eq!(
                settings.cat_coat(),
                effects_core::CatCoat::try_from(name.to_owned()).unwrap()
            );
        }
    }

    #[test]
    fn only_supported_frame_rates_override_the_saved_choice() {
        let mut settings = effects_core::Settings::default();
        for fps in effects_core::FRAME_RATES {
            overrides(&["--fps".into(), fps.to_string()], &mut settings);
            assert_eq!(settings.fps(), fps);
        }
        settings.set_fps(20);
        for args in [
            vec![],
            vec!["--fps".into()],
            vec!["--fps".into(), "45".into()],
        ] {
            overrides(&args, &mut settings);
            assert_eq!(settings.fps(), 20);
        }
    }
}
