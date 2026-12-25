//! Whether the app in front is a game, for which the snow makes way.

use effects_core::power;

/// `class` is what KWin calls the window's app; `pid` is its process.
pub fn is_game(pid: u32, class: &str) -> bool {
    let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let path = path.map(|p| p.to_string_lossy().into_owned());
    classify(class, path.as_deref(), || from_steam(pid, status))
}

fn classify(class: &str, path: Option<&str>, steam: impl FnOnce() -> bool) -> bool {
    let game = |child| power::is_game(None, path, Some(class), child);
    // Steam's own windows aren't games, whoever started them.
    game(false) || game(true) && steam()
}

/// Whether Steam started `pid`, perhaps through a few helpers.
fn from_steam(pid: u32, status: impl Fn(u32) -> Option<(String, u32)>) -> bool {
    std::iter::successors(status(pid), |(_, parent)| status(*parent))
        .skip(1)
        .take(4)
        .any(|(name, _)| power::is_steam_launcher_process(&name))
}

/// A process's name and its parent.
fn status(pid: u32) -> Option<(String, u32)> {
    parse(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// Reads `/proc/<pid>/stat`: "1234 (name, with anything in it) S 1 ...".
fn parse(stat: &str) -> Option<(String, u32)> {
    let (start, rest) = stat.rsplit_once(')')?;
    let (_, name) = start.split_once('(')?;
    let parent = rest.split_whitespace().nth(1)?.parse().ok()?;
    Some((name.to_owned(), parent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_known_by_class_path_or_parent() {
        let proton = "/home/a/.steam/steamapps/common/Proton 9.0/files/bin/wine64-preloader";
        assert!(classify("steam_app_570", None, || false));
        assert!(classify("dota2", Some(proton), || false));
        assert!(classify("game", Some("/opt/game/run"), || true));
        assert!(!classify("game", Some("/opt/game/run"), || false));
        let helper = "/home/a/.steam/ubuntu12_64/steamwebhelper";
        assert!(!classify("steam", Some(helper), || true));
    }

    #[test]
    fn a_child_of_steam_is_found_through_its_helpers() {
        let table = |pid| {
            let (name, parent) = match pid {
                9 => ("game (beta)", 8),
                8 => ("sh", 7),
                7 => ("reaper", 6),
                6 => ("steam", 1),
                5 => ("konsole", 1),
                1 => ("systemd", 0),
                _ => return None,
            };
            Some((name.to_owned(), parent))
        };
        assert!(from_steam(9, table));
        assert!(!from_steam(5, table));
        assert_eq!(
            parse("9 (game (beta)) S 8 9 9 0").unwrap(),
            table(9).unwrap()
        );
    }
}
