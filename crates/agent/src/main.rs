//! The always-on agent: snow over every screen, controlled from the menu bar.
//!
//! `--density <preset>` and `--wind <preset>` pick presets (0 = lightest, calmest) over the saved
//! ones. `--fps <15|20|30|60>` overrides the saved frame rate. `--dock-support` turns Dock/taskbar
//! support on without asking for Accessibility; `--no-dock-support` turns it off. The exact Dock
//! position needs an existing grant.
//! `--measure <warmup-secs> <measure-secs> [report-path]` reports CPU and frame counters for the
//! measured window, then exits. A measurement uses only its flags and leaves saved settings alone.
//! On the Mac, `--cat <ginger|grey|black|white>` includes a cat in the measurement.

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(any(target_os = "macos", windows))]
mod measure;
#[cfg(test)]
#[path = "../windows/res.rs"]
mod res;

#[cfg(target_os = "linux")]
use platform_linux as platform;
#[cfg(target_os = "macos")]
use platform_mac as platform;
#[cfg(windows)]
use platform_win as platform;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // An update says what it is before it takes the place of the version that runs.
    #[cfg(target_os = "linux")]
    if args.iter().any(|a| a == "--version") {
        println!("Mistle {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let measuring = args.iter().any(|a| a == "--measure");
    #[cfg(windows)]
    if measuring {
        platform::attach_parent_console();
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    if measuring {
        eprintln!("--measure is only available on macOS and Windows.");
        std::process::exit(2);
    }
    #[cfg(any(target_os = "macos", windows))]
    let measure = match parse_measure_args(&args) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };
    let path = (!measuring).then(platform::settings_path);
    // Only the Mac needs a permission to know where its Dock is.
    let mut settings = initial_settings(path.as_deref(), cfg!(not(target_os = "macos")));
    if let Err(err) = overrides(&args, &mut settings) {
        eprintln!("{err}");
        std::process::exit(2);
    }
    #[cfg(any(target_os = "macos", windows))]
    if let Some(m) = measure {
        measure::spawn(m.warmup, m.measure, m.report);
    }
    platform::run(platform::Options { settings, path });
}

fn initial_settings(path: Option<&std::path::Path>, dock_default: bool) -> effects_core::Settings {
    path.map_or_else(
        || effects_core::Settings {
            dock_support: dock_default,
            ..effects_core::Settings::default()
        },
        |path| effects_core::Settings::load_with_dock_default(path, dock_default),
    )
}

#[cfg(any(target_os = "macos", windows, test))]
#[derive(Debug, PartialEq)]
struct MeasureArgs {
    warmup: f64,
    measure: f64,
    report: Option<String>,
}

#[cfg(any(target_os = "macos", windows, test))]
fn parse_measure_args(args: &[String]) -> Result<Option<MeasureArgs>, String> {
    let Some(i) = args.iter().position(|a| a == "--measure") else {
        return Ok(None);
    };
    let usage = "Usage: --measure <warmup-secs> <measure-secs> [report-path]";
    let parse = |n: usize| -> Result<f64, String> {
        args.get(i + n)
            .and_then(|s| s.parse::<f64>().ok())
            .ok_or_else(|| format!("Invalid --measure arguments. {usage}"))
    };
    let warmup = parse(1)?;
    let measure = parse(2)?;
    if !warmup.is_finite()
        || warmup < 0.0
        || std::time::Duration::try_from_secs_f64(warmup).is_err()
    {
        return Err(format!(
            "Invalid --measure warmup duration ({warmup}): must be finite and >= 0. {usage}"
        ));
    }
    if !measure.is_finite()
        || measure <= 0.0
        || std::time::Duration::try_from_secs_f64(measure).is_err()
    {
        return Err(format!(
            "Invalid --measure duration ({measure}): must be finite and > 0. {usage}"
        ));
    }
    let report = args.get(i + 3).filter(|s| !s.starts_with("--")).cloned();
    Ok(Some(MeasureArgs {
        warmup,
        measure,
        report,
    }))
}

fn overrides(args: &[String], settings: &mut effects_core::Settings) -> Result<(), String> {
    apply_overrides(args, settings, cfg!(target_os = "macos"))
}

fn apply_overrides(
    args: &[String],
    settings: &mut effects_core::Settings,
    support_cat: bool,
) -> Result<(), String> {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--measure") {
        // The reference scene has no cat.
        settings.cat_enabled = Some(false);
        if has("--cat") && support_cat {
            let coat = value("--cat")
                .and_then(|s| effects_core::CatCoat::try_from(s.clone()).ok())
                .ok_or_else(|| {
                    "Invalid --cat value. Usage: --cat <ginger|grey|black|white>".to_owned()
                })?;
            settings.cat_enabled = Some(true);
            settings.cat_coat = Some(coat);
        } else if has("--cat") {
            eprintln!("--cat is not supported on Windows; ignoring.");
        }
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
    for arg in args {
        match arg.as_str() {
            "--dock-support" => settings.dock_support = true,
            "--no-dock-support" => settings.dock_support = false,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_cat_is_opt_in_and_uses_the_requested_coat() {
        let mut settings = effects_core::Settings::default();
        apply_overrides(
            &["--measure".into(), "0".into(), "1".into()],
            &mut settings,
            true,
        )
        .unwrap();
        assert!(!settings.cat_enabled());
        for name in ["ginger", "grey", "black", "white"] {
            apply_overrides(
                &["--measure", "0", "1", "--cat", name].map(String::from),
                &mut settings,
                true,
            )
            .unwrap();
            assert!(settings.cat_enabled());
            assert_eq!(
                settings.cat_coat(),
                effects_core::CatCoat::try_from(name.to_owned()).unwrap()
            );
        }
    }

    #[test]
    fn windows_measurement_ignores_cat_and_applies_snow_flags() {
        let mut settings = effects_core::Settings::default();
        apply_overrides(
            &[
                "--measure",
                "1",
                "5",
                "--density",
                "3",
                "--wind",
                "2",
                "--fps",
                "60",
                "--dock-support",
                "--cat",
                "ginger",
            ]
            .map(String::from),
            &mut settings,
            false,
        )
        .unwrap();
        assert!(!settings.cat_enabled());
        assert_eq!(settings.cat_coat, None);
        assert_eq!(settings.density(), 3);
        assert_eq!(settings.wind(), 2);
        assert_eq!(settings.fps(), 60);
        assert!(settings.dock_support);

        // Missing coat value after `--cat` is also ignored cleanly when cat is unsupported.
        let mut bare = effects_core::Settings::default();
        apply_overrides(
            &["--measure", "0", "1", "--cat"].map(String::from),
            &mut bare,
            false,
        )
        .unwrap();
        assert!(!bare.cat_enabled());
    }

    #[test]
    fn only_a_measurement_starts_without_the_cat() {
        let mut settings = effects_core::Settings::default();
        overrides(&["--fps".into(), "20".into()], &mut settings).unwrap();
        assert!(settings.cat_enabled());
    }

    #[test]
    fn invalid_or_missing_cat_value_returns_an_error_instead_of_panicking() {
        for args in [
            &["--measure", "0", "1", "--cat", "calico"][..],
            &["--measure", "0", "1", "--cat"],
            &["--measure", "0", "1", "--cat", "--fps", "30"],
        ] {
            let mut settings = effects_core::Settings::default();
            let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
            let err = apply_overrides(&owned, &mut settings, true).unwrap_err();
            assert!(!err.contains('\n'), "{err:?}");
            assert!(err.contains("--cat"), "{err:?}");
            assert!(!settings.cat_enabled());
        }
    }

    #[test]
    fn only_supported_frame_rates_override_the_saved_choice() {
        let mut settings = effects_core::Settings::default();
        for fps in effects_core::FRAME_RATES {
            overrides(&["--fps".into(), fps.to_string()], &mut settings).unwrap();
            assert_eq!(settings.fps(), fps);
        }
        settings.set_fps(20);
        for args in [
            vec![],
            vec!["--fps".into()],
            vec!["--fps".into(), "45".into()],
        ] {
            overrides(&args, &mut settings).unwrap();
            assert_eq!(settings.fps(), 20);
        }
    }

    #[test]
    fn measure_args_require_finite_non_negative_warmup_and_positive_duration() {
        let parse = |args: &[&str]| {
            let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
            parse_measure_args(&owned)
        };

        assert_eq!(parse(&["mistle-agent", "--fps", "30"]), Ok(None));
        assert_eq!(
            parse(&["mistle-agent", "--measure", "0", "1"]),
            Ok(Some(MeasureArgs {
                warmup: 0.0,
                measure: 1.0,
                report: None,
            }))
        );
        assert_eq!(
            parse(&["mistle-agent", "--measure", "2.5", "10", "out.txt"]),
            Ok(Some(MeasureArgs {
                warmup: 2.5,
                measure: 10.0,
                report: Some("out.txt".into()),
            }))
        );
        assert_eq!(
            parse(&["mistle-agent", "--measure", "1", "5", "--fps", "60"]),
            Ok(Some(MeasureArgs {
                warmup: 1.0,
                measure: 5.0,
                report: None,
            }))
        );

        for invalid in [
            &["--measure"][..],
            &["--measure", "1"],
            &["--measure", "abc", "1"],
            &["--measure", "1", "xyz"],
            &["--measure", "-0.1", "1"],
            &["--measure", "NaN", "1"],
            &["--measure", "inf", "1"],
            &["--measure", "-inf", "1"],
            &["--measure", "1e300", "1"],
            &["--measure", "0", "0"],
            &["--measure", "0", "-0.0"],
            &["--measure", "0", "-5"],
            &["--measure", "0", "NaN"],
            &["--measure", "0", "inf"],
            &["--measure", "0", "1e300"],
        ] {
            assert!(parse(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn initial_settings_and_dock_flags_respect_platform_default_and_explicit_overrides() {
        // Measurement mode (`path == None`) starts from the platform's dock default.
        assert!(!initial_settings(None, false).dock_support);
        assert!(initial_settings(None, true).dock_support);

        let dir = std::env::temp_dir().join(format!("mistle-agent-dock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        // Fresh profile on disk follows `dock_default`.
        assert!(!initial_settings(Some(&path), false).dock_support);
        assert!(initial_settings(Some(&path), true).dock_support);

        // Explicit opt-out on disk overrides `dock_default = true`.
        std::fs::write(&path, r#"{"dock_support":false}"#).unwrap();
        assert!(!initial_settings(Some(&path), true).dock_support);

        // Omitted `dock_support` on disk falls back to `dock_default`.
        std::fs::write(&path, r#"{"fps":60}"#).unwrap();
        assert!(!initial_settings(Some(&path), false).dock_support);
        assert!(initial_settings(Some(&path), true).dock_support);

        // CLI flags override in order (`--dock-support` / `--no-dock-support`).
        let mut settings = initial_settings(None, true);
        apply_overrides(&["--no-dock-support".into()], &mut settings, false).unwrap();
        assert!(!settings.dock_support);
        apply_overrides(&["--dock-support".into()], &mut settings, false).unwrap();
        assert!(settings.dock_support);
        apply_overrides(
            &["--dock-support".into(), "--no-dock-support".into()],
            &mut settings,
            false,
        )
        .unwrap();
        assert!(!settings.dock_support);
        apply_overrides(
            &["--no-dock-support".into(), "--dock-support".into()],
            &mut settings,
            false,
        )
        .unwrap();
        assert!(settings.dock_support);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
