#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Thermal {
    #[default]
    Nominal,
    Fair,
    Serious,
    Critical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub on_battery: bool,
    pub low_power: bool,
    pub thermal: Thermal,
}

impl PowerState {
    pub fn pause_for_thermal(self) -> bool {
        self.thermal == Thermal::Critical
    }

    pub fn flake_scale(self) -> f32 {
        match (self.thermal, self.on_battery || self.low_power) {
            (Thermal::Critical, _) => 0.0,
            (Thermal::Serious, true) => 0.25,
            (Thermal::Serious, _) | (_, true) => 0.5,
            _ => 1.0,
        }
    }

    /// Battery alone still welcomes a visitor; Low Power Mode and heat do not.
    pub fn allows_surprises(self) -> bool {
        !self.low_power && matches!(self.thermal, Thermal::Nominal | Thermal::Fair)
    }

    pub fn saving(self) -> bool {
        !self.pause_for_thermal() && self.flake_scale() < 1.0
    }
}

pub fn is_steam_launcher_process(name: &str) -> bool {
    ["steam_osx", "reaper", "steam", "steam.exe"]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
}

pub fn is_steam_helper_process(name: &str) -> bool {
    is_steam_launcher_process(name)
        || name
            .get(..12)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("steam helper"))
        || [
            "steamwebhelper",
            "steamwebhelper.exe",
            "ipcserver",
            "steam_monitor",
            "crashhandler",
        ]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
}

pub fn is_game(
    category: Option<&str>,
    path: Option<&str>,
    bundle_id: Option<&str>,
    steam_child: bool,
) -> bool {
    let id = bundle_id.unwrap_or_default().to_ascii_lowercase();
    if matches!(
        id.as_str(),
        "app.getmistle.mistle" | "app.getmistle.mistle.home" | "com.valvesoftware.steam"
    ) || id.starts_with("com.valvesoftware.steam.")
    {
        return false;
    }

    let mut path = path.unwrap_or_default().replace('\\', "/");
    path.make_ascii_lowercase();
    if path.contains("/steamapps/common/") {
        // A game can share a helper's name.
        return !path.split('/').any(|part| part == "steam.app");
    }
    let file = path.trim_end_matches('/').rsplit('/').next();
    let mut apps = path.split('/').filter_map(|part| part.strip_suffix(".app"));
    if file.is_some_and(is_steam_helper_process) || apps.any(is_steam_helper_process) {
        return false;
    }

    let category = category.unwrap_or_default().to_ascii_lowercase();
    steam_child
        || id.starts_with("steam_app_")
        || category == "public.app-category.games"
        || (category.starts_with("public.app-category.") && category.ends_with("-games"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_still_welcomes_hesper_but_low_power_and_heat_do_not() {
        let battery = PowerState {
            on_battery: true,
            ..PowerState::default()
        };
        assert!(battery.allows_surprises());
        assert!(
            !PowerState {
                low_power: true,
                ..battery
            }
            .allows_surprises()
        );
        for thermal in [Thermal::Serious, Thermal::Critical] {
            assert!(!PowerState { thermal, ..battery }.allows_surprises());
        }
    }

    #[test]
    fn battery_and_low_power_combine_with_heat_but_not_each_other() {
        assert_eq!(PowerState::default().flake_scale(), 1.0);
        for (thermal, normal, limited) in [
            (Thermal::Nominal, 1.0, 0.5),
            (Thermal::Fair, 1.0, 0.5),
            (Thermal::Serious, 0.5, 0.25),
            (Thermal::Critical, 0.0, 0.0),
        ] {
            for (on_battery, low_power, scale) in [
                (false, false, normal),
                (true, false, limited),
                (false, true, limited),
                (true, true, limited),
            ] {
                let power = PowerState {
                    on_battery,
                    low_power,
                    thermal,
                };
                assert_eq!(power.flake_scale(), scale, "{power:?}");
                assert_eq!(power.pause_for_thermal(), scale == 0.0, "{power:?}");
                assert_eq!(power.saving(), scale == 0.5 || scale == 0.25, "{power:?}");
            }
        }
    }

    #[test]
    fn only_steam_launchers_and_their_helpers_match() {
        for name in ["steam_osx", "Reaper", "Steam", "STEAM.EXE"] {
            assert!(is_steam_launcher_process(name), "{name}");
            assert!(is_steam_helper_process(name), "{name}");
        }
        for name in [
            "Steam Helper",
            "Steam Helper (Renderer)",
            "Steam Helper (GPU)",
            "SteamWebHelper",
            "STEAMWEBHELPER.EXE",
            "IPCServer",
            "Steam_Monitor",
            "CrashHandler",
        ] {
            assert!(!is_steam_launcher_process(name), "{name}");
            assert!(is_steam_helper_process(name), "{name}");
        }
        for name in ["", "Steamboat", "game.exe"] {
            assert!(!is_steam_launcher_process(name), "{name}");
            assert!(!is_steam_helper_process(name), "{name}");
        }
    }

    #[test]
    fn game_categories_include_genres() {
        for category in [
            "public.app-category.games",
            "public.app-category.action-games",
            "PUBLIC.APP-CATEGORY.ROLE-PLAYING-GAMES",
        ] {
            assert!(is_game(Some(category), None, None, false), "{category}");
        }
        for category in [
            "public.app-category.productivity",
            "public.app-category.developer-tools",
            "public.app-category.games.tools",
            "other.action-games",
        ] {
            assert!(!is_game(Some(category), None, None, false), "{category}");
        }
    }

    #[test]
    fn steam_games_can_be_known_by_path_bundle_or_parent() {
        for path in [
            "/Users/me/Library/Application Support/Steam/steamapps/common/Game/Game.app",
            r"C:\Steam\SteamApps\Common\Game\Game.exe",
            "/Steam/steamapps/common/Reaper/reaper",
        ] {
            assert!(is_game(None, Some(path), None, false), "{path}");
        }
        assert!(is_game(None, None, Some("Steam_App_123"), false));
        assert!(is_game(None, Some("/Games/Game.app"), None, true));
        assert!(!is_game(
            None,
            Some("/Steam/steamapps/commonplace/Game"),
            None,
            false
        ));
        assert!(!is_game(None, None, None, false));
    }

    #[test]
    fn opening_our_settings_in_a_steam_install_never_pauses_snow() {
        let path = "/Steam/steamapps/common/Mistle/Mistle.app/Contents/Helpers/Home.app";
        assert!(!is_game(
            None,
            Some(path),
            Some("app.getmistle.mistle.home"),
            true
        ));
    }

    #[test]
    fn the_steam_client_and_helpers_are_never_games() {
        let games = Some("public.app-category.games");
        for id in ["com.valvesoftware.Steam", "com.valvesoftware.STEAM.helper"] {
            assert!(!is_game(
                games,
                Some("/steamapps/common/Game"),
                Some(id),
                true
            ));
        }
        for path in [
            "/Applications/Steam.app",
            "/Applications/Steam.app/Contents/MacOS/steam_osx",
            "/steamapps/common/Steam.app",
            "/Steam Helper.app/Contents/MacOS/Helper",
            r"C:\Steam\Steam.exe",
            r"C:\Steam\bin\SteamWebHelper.exe",
            "Steam Helper",
            "reaper",
        ] {
            assert!(
                !is_game(games, Some(path), Some("steam_app_1"), true),
                "{path}"
            );
        }
    }
}
