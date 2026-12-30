//! Notification-area icon and native menu model.

#[cfg(windows)]
mod sys;

use std::collections::{BTreeMap, BTreeSet};

use effects_core::panel::{
    Action, BREAK_TITLE, BreakLine, Button, GAUGE_TITLES, Panel, State, Status,
};
use effects_core::{tr, tr_with};

#[cfg(windows)]
pub use sys::Tray;

pub const TRAY_ICON_GUID_U128: u128 = 0x7294_b1d4_cedd_401e_808a_da08_932c_d694;
pub const TOOLTIP_MAX_UNITS: usize = 128;
pub const ICON_SIZES: [u32; 3] = [18, 36, 54];
/// Minimum Windows 10 build (1903) where undocumented `uxtheme.dll` ordinal 135 is
/// `SetPreferredAppMode(PreferredAppMode)` rather than 1809's `AllowDarkModeForApp(bool)`.
pub const MIN_DARK_MENU_BUILD: u32 = 18_362;
pub const PREFERRED_APP_MODE_DEFAULT: i32 = 0;
pub const PREFERRED_APP_MODE_FORCE_DARK: i32 = 2;
pub const PREFERRED_APP_MODE_FORCE_LIGHT: i32 = 3;

/// Returns whether undocumented `uxtheme.dll` dark-menu ordinals have the Win10 1903+ ABI.
pub const fn supports_dark_menu_theme(build: Option<u32>) -> bool {
    match build {
        Some(b) => b >= MIN_DARK_MENU_BUILD,
        None => false,
    }
}

/// Returns `(PreferredAppMode, AllowDarkModeForWindow)` for the tray menu owner window.
pub const fn menu_theme_mode(high_contrast: bool, dark_taskbar: bool) -> (i32, u8) {
    if high_contrast {
        (PREFERRED_APP_MODE_DEFAULT, 0)
    } else if dark_taskbar {
        (PREFERRED_APP_MODE_FORCE_DARK, 1)
    } else {
        (PREFERRED_APP_MODE_FORCE_LIGHT, 0)
    }
}

macro_rules! glyph_table {
    ($p:literal) => {
        [
            (
                18,
                include_bytes!(concat!(env!("OUT_DIR"), "/tray/", $p, "-1x.bgra")),
            ),
            (
                36,
                include_bytes!(concat!(env!("OUT_DIR"), "/tray/", $p, "-2x.bgra")),
            ),
            (
                54,
                include_bytes!(concat!(env!("OUT_DIR"), "/tray/", $p, "-3x.bgra")),
            ),
        ]
    };
}

const GLYPH_AWAKE: [(u32, &[u8]); 3] = glyph_table!("glyph");
const GLYPH_SLEEPING: [(u32, &[u8]); 3] = glyph_table!("glyph-paused");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    None,
    Check(bool),
    Radio(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Disabled items have `id: None`; enabled items carry their 1-based command ID.
    Item {
        text: String,
        check: Check,
        id: Option<u16>,
    },
    Submenu {
        text: String,
        entries: Vec<Entry>,
    },
    Separator,
}

/// Ordered native-menu entries and 1-based command-ID table built from `panel::Panel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuModel {
    entries: Vec<Entry>,
    actions: Vec<Action>,
}

impl MenuModel {
    /// `esc` tells whether that key brings back what is hidden.
    pub fn from_panel(panel: &Panel, esc: bool) -> Self {
        let mut actions = Vec::new();
        let mut item = |b: Button, check: Check| {
            let id = b.enabled().then(|| {
                actions.push(b.action);
                actions.len() as u16
            });
            let text = match b.action {
                Action::Dock => tr("Taskbar Support").into(),
                Action::ShowElse if esc => format!("{}\tEsc", b.label),
                _ => b.label.into(),
            };
            Entry::Item { text, check, id }
        };
        let info = |text: String| Entry::Item {
            text,
            check: Check::None,
            id: None,
        };

        let mut entries = Vec::with_capacity(18);
        entries.push(info(format_status_line(panel.status)));
        if let Some(rest) = &panel.break_line {
            entries.push(info(rest.text()));
        }
        entries.push(Entry::Separator);

        entries.push(item(panel.primary, Check::None));
        if let Some(end) = panel.end_break {
            entries.push(item(end, Check::None));
        }
        if let Some(durations) = panel.durations() {
            entries.push(Entry::Submenu {
                text: tr(BREAK_TITLE).into(),
                entries: durations
                    .into_iter()
                    .map(|b| item(b, Check::None))
                    .collect(),
            });
        }

        entries.push(Entry::Separator);
        for (title, buttons) in [
            (GAUGE_TITLES[0], panel.density.as_slice()),
            (GAUGE_TITLES[1], panel.wind.as_slice()),
        ] {
            let title = tr(title);
            let text = match buttons.iter().find(|b| b.checked) {
                Some(active) => tr_with("{0} — {1}", &[&title, &active.label]),
                None => title.into(),
            };
            entries.push(Entry::Submenu {
                text,
                entries: buttons
                    .iter()
                    .map(|&b| item(b, Check::Radio(b.checked)))
                    .collect(),
            });
        }

        entries.push(Entry::Separator);
        entries.extend(
            panel
                .switches
                .into_iter()
                .map(|b| item(b, Check::Check(b.checked))),
        );
        entries.push(Entry::Separator);
        let mut undo_remove = panel.undo_remove;
        for b in panel.tiles {
            let is_remove = b.action == Action::Remove;
            entries.push(item(b, Check::None));
            if is_remove && let Some(undo) = undo_remove.take() {
                entries.push(item(undo, Check::None));
            }
        }
        if let Some(undo) = undo_remove {
            entries.push(item(undo, Check::None));
        }
        entries.push(Entry::Separator);
        entries.extend([panel.hide_else, panel.settings, panel.quit].map(|b| item(b, Check::None)));

        Self { entries, actions }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn action(&self, command_id: u16) -> Option<Action> {
        self.actions
            .get(usize::from(command_id.checked_sub(1)?))
            .copied()
    }

    pub fn command_id(&self, action: Action) -> Option<u16> {
        u16::try_from(self.actions.iter().position(|&a| a == action)? + 1).ok()
    }

    pub fn default_command_id(&self) -> Option<u16> {
        self.command_id(Action::Settings)
    }
}

/// Formats `status` for Windows tray headers and tooltips, normalizing macOS's
/// `"Paused for Mission Control"` (`State::Overview`) into `"Paused for Task View"`.
pub fn format_status_line(status: Status) -> String {
    match (status.state, status.warning) {
        (State::Overview, None) => tr("Paused for Task View").into(),
        (State::Overview, Some(warning)) => {
            format!("{}. {}", tr("Paused for Task View"), tr(warning))
        }
        _ => status.text(),
    }
}

/// Formats the tray icon tooltip (`szTip`), preferring an active break's resume/end line when
/// present and applying Windows status terminology.
pub fn format_tooltip(status: Status, break_line: Option<&str>) -> String {
    let body = match break_line.filter(|line| !line.is_empty()) {
        Some(line) => match status.warning {
            Some(warning) => format!("{line}. {}", tr(warning)),
            None => line.into(),
        },
        None => format_status_line(status),
    };
    tr_with("Mistle — {0}", &[&body])
}

/// Formats the tray icon tooltip directly from a `Panel` snapshot.
pub fn format_panel_tooltip(panel: &Panel) -> String {
    let break_text = panel.break_line.as_ref().map(BreakLine::text);
    format_tooltip(panel.status, break_text.as_deref())
}

/// Returns whether a Win32 `COLORREF` (`0x00BBGGRR`) background is dark enough to need a white
/// tray glyph, using Rec. 601 integer luminance (`299*R + 587*G + 114*B < 128_000`).
pub const fn is_dark_colorref(colorref: u32) -> bool {
    let r = colorref & 0xFF;
    let g = (colorref >> 8) & 0xFF;
    let b = (colorref >> 16) & 0xFF;
    299 * r + 587 * g + 114 * b < 128_000
}

/// Byte offset of the non-colliding Win32 menu mnemonic character for known tray labels.
pub fn menu_mnemonic_offset(text: &str) -> Option<usize> {
    match text {
        "Pause Effects"
        | "Resume Effects"
        | "End Break"
        | "Automatic"
        | "Taskbar Support"
        | "Christmas Tree"
        | "Make a Snowball"
        | "Undo Remove Snowballs"
        | "Invite Hesper"
        | "Hide Everything Else"
        | "Settings…"
        | "Quit"
        | "10 Minutes"
        | "30 Minutes"
        | "Very light"
        | "Light"
        | "Moderate"
        | "Heavy"
        | "Calm"
        | "Breeze"
        | "Windy" => Some(0),
        "Snowfall" => Some(4),
        "Take a Break" => Some(7),
        "Remove Snowballs…" => Some(3),
        "Run Snowplow" => Some(9),
        "End Visit" => Some(4),
        "Show Everything" | "Show Everything\tEsc" => Some(1),
        "1 Hour" => Some(2),
        "Very heavy" => Some(6),
        "Blizzard" => Some(3),
        _ if GAUGE_TITLES.iter().any(|&title| {
            text == title
                || text
                    .strip_prefix(title)
                    .is_some_and(|rest| rest.starts_with(" — "))
        }) =>
        {
            Some(0)
        }
        _ => None,
    }
}

/// NUL-terminated UTF-16 menu text with literal `&` doubled and an optional Win32 `&` mnemonic
/// inserted before the character at `mnemonic_byte_offset`.
pub fn encode_menu_text_with_mnemonic(text: &str, mnemonic_byte_offset: Option<usize>) -> Vec<u16> {
    let mut out = Vec::with_capacity(text.len() + 2);
    let mut buf = [0u16; 2];
    for (idx, ch) in text.char_indices() {
        if mnemonic_byte_offset == Some(idx) && ch != '&' {
            out.push(b'&' as u16);
        }
        if ch == '&' {
            out.push(b'&' as u16);
        }
        out.extend_from_slice(ch.encode_utf16(&mut buf));
    }
    out.push(0);
    out
}

/// The labels of one menu level for Win32 `MENUITEMINFOW`, `&` escaped and with their mnemonics.
/// A label without a chosen one takes the first free letter, the starts of its words first. When
/// none is free, a label that can do with another letter moves over.
pub fn encode_menu_labels(entries: &[Entry]) -> Vec<Vec<u16>> {
    let texts: Vec<(&str, bool)> = entries
        .iter()
        .map(|entry| match entry {
            Entry::Item { text, id, .. } => (text.as_str(), id.is_some()),
            Entry::Submenu { text, .. } => (text.as_str(), true),
            Entry::Separator => ("", false),
        })
        .collect();
    let wishes: Vec<Vec<(u8, usize)>> = texts.iter().map(|&(t, on)| letters(t, on)).collect();
    let mut holders = BTreeMap::new();
    for label in 0..wishes.len() {
        settle(label, &wishes, &mut holders, &mut BTreeSet::new());
    }
    texts
        .iter()
        .enumerate()
        .map(|(label, (text, _))| {
            let held = |(letter, _): &&(u8, usize)| holders.get(letter) == Some(&label);
            let mnemonic = wishes[label].iter().find(held).map(|&(_, at)| at);
            match entries[label] {
                Entry::Separator => Vec::new(),
                _ => encode_menu_text_with_mnemonic(text, mnemonic),
            }
        })
        .collect()
}

/// The letters that could open a label and where they stand in it, the best ones first.
fn letters(text: &str, clickable: bool) -> Vec<(u8, usize)> {
    let label = text.split('\t').next().unwrap_or_default();
    let letter = |at: usize| (label.as_bytes()[at].to_ascii_lowercase(), at);
    if let Some(chosen) = menu_mnemonic_offset(text) {
        return vec![letter(chosen)];
    }
    let starts = label
        .char_indices()
        .filter(|&(at, _)| at == 0 || label.as_bytes()[at - 1] == b' ');
    // Turkish has two letters i, so neither is a safe key.
    starts
        .chain(label.char_indices())
        .filter(|&(_, c)| clickable && c.is_ascii_alphabetic() && !c.eq_ignore_ascii_case(&'i'))
        .map(|(at, _)| letter(at))
        .collect()
}

/// Gives `label` a letter, and says whether that worked.
fn settle(
    label: usize,
    wishes: &[Vec<(u8, usize)>],
    holders: &mut BTreeMap<u8, usize>,
    asked: &mut BTreeSet<u8>,
) -> bool {
    let mut wished = wishes[label].iter().map(|&(letter, _)| letter);
    let given = wished
        .clone()
        .find(|letter| !holders.contains_key(letter))
        .or_else(|| {
            wished.find(|&letter| {
                asked.insert(letter) && settle(holders[&letter], wishes, holders, asked)
            })
        });
    if let Some(letter) = given {
        holders.insert(letter, label);
    }
    given.is_some()
}

/// NUL-terminated UTF-16 menu text with `&` doubled so Win32 does not treat it as a mnemonic.
pub fn encode_menu_text(text: &str) -> Vec<u16> {
    encode_menu_text_with_mnemonic(text, None)
}

/// Encodes `text` into `NOTIFYICONDATAW.szTip`, truncating on a char boundary with `…` if needed.
pub fn encode_tooltip(text: &str) -> [u16; TOOLTIP_MAX_UNITS] {
    let mut out = [0u16; TOOLTIP_MAX_UNITS];
    let limit = TOOLTIP_MAX_UNITS - 1;
    let overflow = text.chars().map(char::len_utf16).sum::<usize>() > limit;
    let cap = if overflow { limit - 1 } else { limit };
    let (mut pos, mut buf) = (0, [0u16; 2]);
    for ch in text.chars() {
        let units = ch.encode_utf16(&mut buf);
        if pos + units.len() > cap {
            break;
        }
        out[pos..pos + units.len()].copy_from_slice(units);
        pos += units.len();
    }
    if overflow {
        out[pos] = '…' as u16;
    }
    out
}

pub fn source_for_size(sleeping: bool, target: u32) -> (u32, &'static [u8]) {
    let table = if sleeping {
        &GLYPH_SLEEPING
    } else {
        &GLYPH_AWAKE
    };
    table
        .iter()
        .copied()
        .find(|&(s, _)| s >= target)
        .unwrap_or(table[table.len() - 1])
}

/// Resamples the best-fit decoded glyph to `target_size` and tints it as straight BGRA for dark
/// (white glyph) or light (black glyph) taskbar backgrounds.
pub fn render_icon(sleeping: bool, dark_taskbar: bool, target_size: u32) -> (u32, Vec<u8>) {
    let size = target_size.clamp(1, 256);
    let (src, src_bgra) = source_for_size(sleeping, size);
    let alpha = resample_alpha(src_bgra, src, size);
    let mut bgra = Vec::with_capacity((size * size * 4) as usize);
    for a in alpha {
        let rgb = if dark_taskbar && a > 0 { 0xFF } else { 0 };
        bgra.extend_from_slice(&[rgb, rgb, rgb, a]);
    }
    (size, bgra)
}

fn resample_alpha(src_bgra: &[u8], src: u32, dst: u32) -> Vec<u8> {
    if src == dst {
        return src_bgra.chunks_exact(4).map(|p| p[3]).collect();
    }
    let at = |x: u32, y: u32| src_bgra[((y * src + x) * 4 + 3) as usize] as f32;
    let scale = src as f32 / dst as f32;
    let mut out = Vec::with_capacity((dst * dst) as usize);
    for dy in 0..dst {
        for dx in 0..dst {
            let a = if dst < src {
                let (x0, x1) = (dx as f32 * scale, (dx + 1) as f32 * scale);
                let (y0, y1) = (dy as f32 * scale, (dy + 1) as f32 * scale);
                let (mut sum, mut wsum) = (0.0f32, 0.0f32);
                for sy in (y0.floor() as u32)..(y1.ceil() as u32).min(src) {
                    let wy = (y1.min((sy + 1) as f32) - y0.max(sy as f32)).max(0.0);
                    for sx in (x0.floor() as u32)..(x1.ceil() as u32).min(src) {
                        let w = wy * (x1.min((sx + 1) as f32) - x0.max(sx as f32)).max(0.0);
                        sum += at(sx, sy) * w;
                        wsum += w;
                    }
                }
                if wsum > 0.0 { sum / wsum } else { 0.0 }
            } else {
                let max = (src - 1) as f32;
                let fx = ((dx as f32 + 0.5) * scale - 0.5).clamp(0.0, max);
                let fy = ((dy as f32 + 0.5) * scale - 0.5).clamp(0.0, max);
                let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
                let (x1, y1) = ((x0 + 1).min(src - 1), (y0 + 1).min(src - 1));
                let (tx, ty) = (fx.fract(), fy.fract());
                let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
                let bot = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
                top * (1.0 - ty) + bot * ty
            };
            out.push(a.round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

/// WORD-aligned 1bpp monochrome AND mask for `CreateBitmap` (`1` where alpha is `0`).
pub fn build_and_mask(bgra: &[u8], size: u32) -> Vec<u8> {
    let stride = size.div_ceil(16) as usize * 2;
    let mut mask = vec![0u8; stride * size as usize];
    for y in 0..size {
        for x in 0..size {
            if bgra[((y * size + x) * 4 + 3) as usize] == 0 {
                mask[y as usize * stride + (x as usize / 8)] |= 0x80 >> (x & 7);
            }
        }
    }
    mask
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub x: i32,
    pub y: i32,
}

/// Unpacks signed screen coordinates from `NOTIFYICON_VERSION_4` `wparam` (negative on left/top
/// secondary monitors).
pub fn unpack_anchor(wparam: usize) -> Anchor {
    Anchor {
        x: (wparam & 0xFFFF) as u16 as i16 as i32,
        y: ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32,
    }
}

/// Which `NOTIFYICONDATAW` fields to include in a `NIM_MODIFY` update.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModifyFields {
    pub icon: bool,
    pub tip: bool,
    pub show_tip: bool,
}

impl ModifyFields {
    pub const fn is_empty(self) -> bool {
        !self.icon && !self.tip && !self.show_tip
    }
}

/// Plans `NIM_MODIFY` flags so `NOTIFYICON_VERSION_4` tooltips stay enabled on icon-only refreshes.
pub const fn plan_modify(update_icon: bool, has_icon: bool, update_tip: bool) -> ModifyFields {
    let icon = update_icon && has_icon;
    let tip = update_tip;
    ModifyFields {
        icon,
        tip,
        show_tip: icon || tip,
    }
}

/// Adds a tray icon, deleting any stale `NIF_GUID` entry once before falling back to `uID`.
/// Returns `(added, use_guid)`.
pub fn add_with_guid_recovery(
    use_guid: bool,
    mut try_add: impl FnMut(bool) -> bool,
    mut delete_guid: impl FnMut(),
) -> (bool, bool) {
    if try_add(use_guid) {
        return (true, use_guid);
    }
    if !use_guid {
        return (false, false);
    }
    // A previous crash or Explorer race can leave a stale GUID registration; clear it once.
    delete_guid();
    if try_add(true) {
        return (true, true);
    }
    // `NIF_GUID` also fails if registered under another exe path (e.g. debug vs release).
    if try_add(false) {
        (true, false)
    } else {
        // Explorer may not have started yet. Retry the normal identity when it does.
        (false, true)
    }
}

/// Handles `TaskbarCreated`: modifies the existing icon in place when Explorer still tracks it,
/// falling back to `NIM_ADD` only if `NIM_MODIFY` fails.
pub fn readd_or_modify<C>(
    ctx: &mut C,
    try_modify: impl FnOnce(&C) -> bool,
    try_add: impl FnOnce(&mut C) -> bool,
) -> bool {
    try_modify(ctx) || try_add(ctx)
}

/// Picks the first positive DPI from override, taskbar window, tray window, system, or 96.
pub fn resolve_icon_dpi(
    dpi_override: Option<u32>,
    taskbar_dpi: impl FnOnce() -> u32,
    window_dpi: impl FnOnce() -> u32,
    system_dpi: impl FnOnce() -> u32,
) -> u32 {
    dpi_override
        .filter(|&d| d > 0)
        .or_else(|| {
            let d = taskbar_dpi();
            (d > 0).then_some(d)
        })
        .or_else(|| {
            let d = window_dpi();
            (d > 0).then_some(d)
        })
        .or_else(|| {
            let d = system_dpi();
            (d > 0).then_some(d)
        })
        .unwrap_or(96)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use effects_core::effects_break::Clock;
    use effects_core::panel::{Context, Event, State};
    use effects_core::{DENSITIES, Settings, WINDS};

    use super::*;

    const CLOCK: Clock = Clock {
        unix_ms: 0,
        uptime_ms: None,
    };

    fn ctx() -> Context {
        Context {
            status: State::Snowing.status(false, false),
            event: Event::Idle,
            event_available: true,
            can_remove: true,
            has_home: true,
            can_undo_remove: false,
            can_hide_else: true,
            else_hidden: false,
        }
    }

    fn build(settings: &Settings, context: Context, mins: u64) -> MenuModel {
        let m = MenuModel::from_panel(&Panel::new(settings, context, |_| mins), true);
        fn visit(entries: &[Entry], ids: &mut BTreeSet<u16>, m: &MenuModel) {
            for e in entries {
                match e {
                    Entry::Item { id: Some(cmd), .. } => {
                        let act = m.action(*cmd).unwrap();
                        assert!(*cmd >= 1 && ids.insert(*cmd));
                        assert_eq!(m.command_id(act), Some(*cmd));
                    }
                    Entry::Submenu { entries, .. } => visit(entries, ids, m),
                    _ => {}
                }
            }
        }
        let mut ids = BTreeSet::new();
        visit(m.entries(), &mut ids, &m);
        assert_eq!(ids.len(), m.actions.len());
        assert_eq!(m.action(0), None);
        assert_eq!(m.action((m.actions.len() + 1) as u16), None);
        m
    }

    fn label(e: &Entry) -> &str {
        match e {
            Entry::Item { text, .. } | Entry::Submenu { text, .. } => text,
            Entry::Separator => "---",
        }
    }

    fn has(m: &MenuModel, action: Action) -> bool {
        m.command_id(action).is_some()
    }

    #[test]
    fn running_menu_mirrors_mac_panel_order_and_submenus() {
        let mut settings = Settings {
            dock_support: true,
            ..Default::default()
        };
        let mut tree = settings.tree();
        tree.enabled = true;
        settings.tree = Some(tree);
        let m = build(&settings, ctx(), 0);

        let top: Vec<&str> = m.entries().iter().map(label).collect();
        assert_eq!(
            top,
            [
                "Snowing",
                "---",
                "Pause Effects",
                "Take a Break",
                "---",
                "Density — Light",
                "Wind — Breeze",
                "---",
                "Snowfall",
                "Automatic",
                "Taskbar Support",
                "Christmas Tree",
                "---",
                "Make a Snowball",
                "Remove Snowballs…",
                "Run Snowplow",
                "Invite Hesper",
                "---",
                "Hide Everything Else",
                "Settings…",
                "Quit",
            ]
        );
        for (expected_title, len) in [
            ("Density — Light", DENSITIES.len()),
            ("Wind — Breeze", WINDS.len()),
        ] {
            let sub = m
                .entries()
                .iter()
                .find_map(|e| match e {
                    Entry::Submenu { text, entries } if text == expected_title => Some(entries),
                    _ => None,
                })
                .unwrap();
            let (mut radios, mut active) = (0, 0);
            for e in sub {
                if let Entry::Item {
                    check: Check::Radio(on),
                    id: Some(_),
                    ..
                } = e
                {
                    radios += 1;
                    active += usize::from(*on);
                }
            }
            assert_eq!((sub.len(), radios, active), (len, len, 1));
        }
        let switches: Vec<&str> = m
            .entries()
            .iter()
            .filter_map(|e| match e {
                Entry::Item {
                    text,
                    check: Check::Check(true),
                    ..
                } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(switches, ["Snowfall", "Taskbar Support", "Christmas Tree"]);

        // Relabeling happens only in Windows `MenuModel`; shared `Panel` keeps macOS's "Dock Support".
        let panel = Panel::new(&settings, ctx(), |_| 0);
        assert_eq!(panel.switches[2].action, Action::Dock);
        assert_eq!(panel.switches[2].label, "Dock Support");
        let off = build(&Settings::default(), ctx(), 0);
        assert!(off.entries().iter().any(|e| matches!(
            e,
            Entry::Item {
                text,
                check: Check::Check(false),
                id: Some(id),
            } if text == "Taskbar Support" && off.action(*id) == Some(Action::Dock)
        )));
    }

    #[test]
    fn paused_and_break_states_update_header_primary_and_break_controls() {
        let mut s = Settings {
            paused: true,
            ..Default::default()
        };
        let pctx = Context {
            status: State::Paused.status(false, false),
            ..ctx()
        };
        let paused = build(&s, pctx, 0);
        assert!(!has(&paused, Action::Pause) && has(&paused, Action::Resume));
        assert!(has(&paused, Action::StartBreak(10)));
        assert!(!has(&paused, Action::Make));
        assert!(!has(&paused, Action::Plow) && !has(&paused, Action::Invite));

        s.paused = false;
        s.apply_at(&Action::StartBreak(30).command(&s).unwrap(), CLOCK)
            .unwrap();
        let bctx = Context {
            status: State::Break.status(false, false),
            ..ctx()
        };
        let brk_panel = Panel::new(&s, bctx, |_| 14 * 60 + 30);
        let brk = build(&s, bctx, 14 * 60 + 30);
        assert_eq!(
            (label(&brk.entries()[0]), label(&brk.entries()[1])),
            ("Paused for a break", "Effects resume at 14:30")
        );
        assert_eq!(
            format_panel_tooltip(&brk_panel),
            "Mistle — Effects resume at 14:30"
        );
        assert!(has(&brk, Action::EndBreak) && !has(&brk, Action::StartBreak(10)));
        assert!(!has(&brk, Action::Make));
        assert!(!brk.entries().iter().any(|e| label(e) == BREAK_TITLE));

        s.paused = true;
        let both_panel = Panel::new(&s, bctx, |_| 5);
        let both = build(&s, bctx, 5);
        assert_eq!(
            label(&both.entries()[1]),
            "Break ends at 00:05. Effects stay paused"
        );
        assert_eq!(
            format_panel_tooltip(&both_panel),
            "Mistle — Break ends at 00:05. Effects stay paused"
        );
        assert!(has(&both, Action::Resume) && has(&both, Action::EndBreak));
        assert!(!has(&both, Action::Make));
    }

    #[test]
    fn objects_events_and_status_warnings_match_panel_availability() {
        let s = Settings::default();
        let busy = build(
            &s,
            Context {
                status: State::Snowing.status(true, true),
                event: Event::Plow,
                event_available: true,
                can_remove: false,
                has_home: false,
                ..ctx()
            },
            0,
        );
        assert_eq!(
            label(&busy.entries()[0]),
            "Snowing. Settings and objects not saved"
        );
        for blocked in [
            Action::Remove,
            Action::Plow,
            Action::Invite,
            Action::Settings,
            Action::UndoRemove,
        ] {
            assert!(!has(&busy, blocked));
        }
        assert!(busy.entries().iter().any(|e| matches!(
            e, Entry::Item { text, id: None, .. } if text == "Snowplow Running…"
        )));

        let fs_visit = build(
            &s,
            Context {
                status: State::FullScreen.status(false, true),
                event: Event::Hesper,
                can_undo_remove: true,
                ..ctx()
            },
            0,
        );
        assert_eq!(
            label(&fs_visit.entries()[0]),
            "Paused for full screen. Objects not saved"
        );
        assert!(has(&fs_visit, Action::Remove) && has(&fs_visit, Action::UndoRemove));
        assert!(!has(&fs_visit, Action::EndVisit));

        let visit = build(
            &s,
            Context {
                event: Event::Hesper,
                ..ctx()
            },
            0,
        );
        assert!(has(&visit, Action::EndVisit));
        assert!(!has(&visit, Action::Plow) && !has(&visit, Action::Invite));
    }

    #[test]
    fn show_everything_names_esc_only_while_the_key_does_it() {
        let hidden = Context {
            else_hidden: true,
            ..ctx()
        };
        let panel = Panel::new(&Settings::default(), hidden, |_| 0);
        for (esc, text) in [(true, "Show Everything\tEsc"), (false, "Show Everything")] {
            let menu = MenuModel::from_panel(&panel, esc);
            assert!(menu.entries().iter().any(|entry| label(entry) == text));
            assert_eq!(menu_mnemonic_offset(text), Some(1));
        }
    }

    #[test]
    fn every_mac_panel_action_is_reachable() {
        let mut s = Settings::default();
        let mut seen = build(
            &s,
            Context {
                can_undo_remove: true,
                ..ctx()
            },
            0,
        )
        .actions;
        seen.extend(
            build(
                &s,
                Context {
                    event: Event::Hesper,
                    else_hidden: true,
                    ..ctx()
                },
                0,
            )
            .actions,
        );
        s.paused = true;
        s.apply_at(&Action::StartBreak(10).command(&s).unwrap(), CLOCK)
            .unwrap();
        seen.extend(build(&s, ctx(), 10).actions);

        let expected = [
            Action::Pause,
            Action::Resume,
            Action::StartBreak(10),
            Action::StartBreak(30),
            Action::StartBreak(60),
            Action::EndBreak,
            Action::Snowfall,
            Action::Automatic,
            Action::Dock,
            Action::Tree,
            Action::Make,
            Action::Remove,
            Action::Plow,
            Action::Invite,
            Action::EndVisit,
            Action::HideElse,
            Action::ShowElse,
            Action::Settings,
            Action::Quit,
            Action::UndoRemove,
        ]
        .into_iter()
        .chain((0..DENSITIES.len()).map(Action::Density))
        .chain((0..WINDS.len()).map(Action::Wind));
        for action in expected {
            assert!(seen.contains(&action), "missing {action:?}");
        }
    }

    #[test]
    fn decoded_tray_icons_match_expected_sizes_and_render_for_dpi_and_theme() {
        for sleeping in [false, true] {
            for size in ICON_SIZES {
                let (actual, bytes) = source_for_size(sleeping, size);
                assert_eq!((actual, bytes.len()), (size, (size * size * 4) as usize));
                let max_a = bytes.chunks_exact(4).map(|p| p[3]).max().unwrap_or(0);
                assert!(if !sleeping {
                    max_a == 255
                } else {
                    max_a > 0 && max_a < 200
                });
            }
        }
        assert_eq!(
            [16, 20, 24, 32, 40, 48, 64].map(|s| source_for_size(false, s).0),
            [18, 36, 36, 36, 54, 54, 54]
        );
        for target in [16u32, 20, 24, 32, 48, 64] {
            let (size, dark) = render_icon(false, true, target);
            let (_, light) = render_icon(false, false, target);
            assert_eq!((size, dark.len()), (target, (target * target * 4) as usize));
            assert!(
                dark.chunks_exact(4)
                    .any(|p| p[3] > 0 && p[..3] == [255, 255, 255])
            );
            assert!(
                dark.chunks_exact(4)
                    .filter(|p| p[3] == 0)
                    .all(|p| p[..3] == [0, 0, 0])
            );
            assert!(light.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]));
            let mask = build_and_mask(&dark, target);
            assert_eq!(
                mask.len(),
                target.div_ceil(16) as usize * 2 * target as usize
            );
            assert!(mask.iter().any(|&b| b != 0) && mask.iter().any(|&b| b != 0xFF));
        }
    }

    #[test]
    fn tooltip_menu_text_and_anchor_helpers_handle_edge_cases() {
        let tip = format!("Mistle — {}", State::Break.status(true, false).line());
        let enc = encode_tooltip(&tip);
        let nul = enc.iter().position(|&c| c == 0).unwrap();
        assert_eq!(String::from_utf16(&enc[..nul]).unwrap(), tip);

        let trunc = encode_tooltip(&"❄😀".repeat(80));
        let end = trunc.iter().position(|&c| c == 0).unwrap();
        assert!(end < TOOLTIP_MAX_UNITS && trunc[end - 1] == '…' as u16);
        assert!(String::from_utf16(&trunc[..end]).is_ok());

        let wide = encode_menu_text("A & B");
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
            "A && B"
        );

        let packed = ((-120i16 as u16) as usize) | (((-40i16 as u16) as usize) << 16);
        assert_eq!(unpack_anchor(packed), Anchor { x: -120, y: -40 });
    }

    #[test]
    fn plan_modify_keeps_show_tip_whenever_any_field_updates() {
        assert_eq!(
            plan_modify(true, true, false),
            ModifyFields {
                icon: true,
                tip: false,
                show_tip: true,
            }
        );
        assert_eq!(
            plan_modify(false, true, true),
            ModifyFields {
                icon: false,
                tip: true,
                show_tip: true,
            }
        );
        assert_eq!(
            plan_modify(true, true, true),
            ModifyFields {
                icon: true,
                tip: true,
                show_tip: true,
            }
        );
        assert_eq!(
            plan_modify(true, false, true),
            ModifyFields {
                icon: false,
                tip: true,
                show_tip: true,
            }
        );
        assert!(plan_modify(true, false, false).is_empty());
        assert!(plan_modify(false, true, false).is_empty());
    }

    #[test]
    fn guid_recovery_deletes_and_retries_once_before_falling_back_to_uid() {
        let calls = std::cell::RefCell::new(Vec::new());
        assert_eq!(
            add_with_guid_recovery(
                true,
                |guid| {
                    calls.borrow_mut().push(("add", guid));
                    true
                },
                || calls.borrow_mut().push(("del", true)),
            ),
            (true, true)
        );
        assert_eq!(*calls.borrow(), [("add", true)]);

        // First GUID add fails, NIM_DELETE clears stale entry, second GUID add succeeds.
        calls.borrow_mut().clear();
        let mut attempts = 0;
        assert_eq!(
            add_with_guid_recovery(
                true,
                |guid| {
                    calls.borrow_mut().push(("add", guid));
                    attempts += 1;
                    attempts == 2
                },
                || calls.borrow_mut().push(("del", true)),
            ),
            (true, true)
        );
        assert_eq!(
            *calls.borrow(),
            [("add", true), ("del", true), ("add", true)]
        );

        // Both GUID attempts fail -> falls back to uID.
        calls.borrow_mut().clear();
        assert_eq!(
            add_with_guid_recovery(
                true,
                |guid| {
                    calls.borrow_mut().push(("add", guid));
                    !guid
                },
                || calls.borrow_mut().push(("del", true)),
            ),
            (true, false)
        );
        assert_eq!(
            *calls.borrow(),
            [("add", true), ("del", true), ("add", true), ("add", false)]
        );

        // Already on uID -> no GUID delete attempt.
        calls.borrow_mut().clear();
        assert_eq!(
            add_with_guid_recovery(
                false,
                |guid| {
                    calls.borrow_mut().push(("add", guid));
                    false
                },
                || calls.borrow_mut().push(("del", true)),
            ),
            (false, false)
        );
        assert_eq!(*calls.borrow(), [("add", false)]);
    }

    #[test]
    fn a_late_explorer_can_add_the_icon_with_its_usual_guid() {
        let (added, guid) = add_with_guid_recovery(true, |_| false, || {});
        assert!(!added);
        let mut adds = 0;
        let mut registered = false;
        for _ in 0..2 {
            assert!(readd_or_modify(
                &mut registered,
                |added| *added,
                |added| {
                    adds += 1;
                    *added = add_with_guid_recovery(guid, |guid| guid, || {}).0;
                    *added
                },
            ));
        }
        assert_eq!(adds, 1);
    }

    #[test]
    fn readd_prefers_modify_in_place_and_only_falls_back_to_add_on_failure() {
        let mut add_called = false;
        assert!(readd_or_modify(
            &mut add_called,
            |_| true,
            |called| {
                *called = true;
                true
            }
        ));
        assert!(!add_called);

        assert!(readd_or_modify(
            &mut add_called,
            |_| false,
            |called| {
                *called = true;
                true
            }
        ));
        assert!(add_called);

        let mut failed_add_called = false;
        assert!(!readd_or_modify(
            &mut failed_add_called,
            |_| false,
            |called| {
                *called = true;
                false
            }
        ));
        assert!(failed_add_called);
    }

    #[test]
    fn resolve_icon_dpi_prefers_override_then_taskbar_then_window_then_system_then_96() {
        assert_eq!(
            resolve_icon_dpi(
                Some(144),
                || panic!("unused"),
                || panic!("unused"),
                || panic!("unused")
            ),
            144
        );
        assert_eq!(
            resolve_icon_dpi(None, || 192, || panic!("unused"), || panic!("unused")),
            192
        );
        assert_eq!(
            resolve_icon_dpi(Some(0), || 0, || 120, || panic!("unused")),
            120
        );
        assert_eq!(resolve_icon_dpi(None, || 0, || 0, || 144), 144);
        assert_eq!(resolve_icon_dpi(None, || 0, || 0, || 0), 96);
    }

    #[test]
    fn high_contrast_luminance_distinguishes_dark_and_light_backgrounds() {
        assert!(is_dark_colorref(0x0000_0000)); // Black
        assert!(!is_dark_colorref(0x00FF_FFFF)); // White
        assert!(!is_dark_colorref(0x00EF_FAFF)); // Windows High Contrast Desert (#FFFAEF)
        assert!(is_dark_colorref(0x0036_322D)); // Windows High Contrast Dusk (#2D3236)
        assert!(is_dark_colorref(0x007F_7F7F)); // Luma 127_000 < 128_000
        assert!(!is_dark_colorref(0x0080_8080)); // Luma 128_000 >= 128_000
        // Win32 COLORREF layout is 0x00BBGGRR: green dominates luminance.
        assert!(is_dark_colorref(0x0000_00FF)); // Pure red: 76_245
        assert!(!is_dark_colorref(0x0000_FF00)); // Pure green: 149_685
        assert!(is_dark_colorref(0x00FF_0000)); // Pure blue: 29_070
        assert!(is_dark_colorref(0xFF00_0000)); // Upper byte ignored
    }

    #[test]
    fn dark_menu_theme_gates_on_win10_1903_and_tracks_high_contrast_and_taskbar() {
        assert!(!supports_dark_menu_theme(None));
        assert!(!supports_dark_menu_theme(Some(17_763))); // Windows 10 1809
        assert!(!supports_dark_menu_theme(Some(18_361)));
        assert!(supports_dark_menu_theme(Some(18_362))); // Windows 10 1903
        assert!(supports_dark_menu_theme(Some(22_000))); // Windows 11 21H2

        assert_eq!(menu_theme_mode(true, true), (PREFERRED_APP_MODE_DEFAULT, 0));
        assert_eq!(
            menu_theme_mode(true, false),
            (PREFERRED_APP_MODE_DEFAULT, 0)
        );
        assert_eq!(
            menu_theme_mode(false, true),
            (PREFERRED_APP_MODE_FORCE_DARK, 1)
        );
        assert_eq!(
            menu_theme_mode(false, false),
            (PREFERRED_APP_MODE_FORCE_LIGHT, 0)
        );
    }

    #[test]
    fn overview_status_maps_mission_control_to_task_view_in_menu_and_tooltip() {
        let plain = State::Overview.status(false, false);
        assert_eq!(format_status_line(plain), "Paused for Task View");
        assert_eq!(format_tooltip(plain, None), "Mistle — Paused for Task View");

        let warned = State::Overview.status(true, false);
        assert_eq!(
            format_status_line(warned),
            "Paused for Task View. Settings not saved"
        );
        assert_eq!(
            format_tooltip(warned, None),
            "Mistle — Paused for Task View. Settings not saved"
        );

        let settings = Settings::default();
        let overview = build(
            &settings,
            Context {
                status: warned,
                ..ctx()
            },
            0,
        );
        assert_eq!(
            label(&overview.entries()[0]),
            "Paused for Task View. Settings not saved"
        );
        assert!(!has(&overview, Action::Make));

        let break_warned = State::Break.status(true, false);
        assert_eq!(
            format_tooltip(break_warned, Some("Effects resume at 14:30")),
            "Mistle — Effects resume at 14:30. Settings not saved"
        );
        assert_eq!(
            format_tooltip(break_warned, None),
            "Mistle — Paused for a break. Settings not saved"
        );
    }

    #[test]
    fn submenu_titles_show_active_density_and_wind_with_unchecked_fallback() {
        let mut settings = Settings::default();
        settings.set_density(3);
        settings.set_wind(3);
        let custom = build(&settings, ctx(), 0);
        let top: Vec<&str> = custom.entries().iter().map(label).collect();
        assert!(top.contains(&"Density — Heavy"));
        assert!(top.contains(&"Wind — Blizzard"));

        let mut panel = Panel::new(&settings, ctx(), |_| 0);
        for b in &mut panel.density {
            b.checked = false;
        }
        for b in &mut panel.wind {
            b.checked = false;
        }
        let fallback = MenuModel::from_panel(&panel, true);
        let fallback_top: Vec<&str> = fallback.entries().iter().map(label).collect();
        assert!(fallback_top.contains(&"Density"));
        assert!(fallback_top.contains(&"Wind"));
    }

    #[test]
    fn undo_remove_is_placed_directly_after_remove_snowballs_and_settings_is_default() {
        let settings = Settings::default();
        let with_undo = build(
            &settings,
            Context {
                can_undo_remove: true,
                ..ctx()
            },
            0,
        );
        let top: Vec<&str> = with_undo.entries().iter().map(label).collect();
        let remove_idx = top
            .iter()
            .position(|&s| s == "Remove Snowballs…")
            .expect("Remove Snowballs… entry");
        assert_eq!(
            &top[remove_idx - 1..],
            [
                "Make a Snowball",
                "Remove Snowballs…",
                "Undo Remove Snowballs",
                "Run Snowplow",
                "Invite Hesper",
                "---",
                "Hide Everything Else",
                "Settings…",
                "Quit",
            ]
        );
        assert_eq!(
            with_undo.default_command_id(),
            with_undo.command_id(Action::Settings)
        );
        assert!(with_undo.default_command_id().is_some());

        let no_home = build(
            &settings,
            Context {
                has_home: false,
                ..ctx()
            },
            0,
        );
        assert_eq!(no_home.default_command_id(), None);
    }

    #[test]
    fn make_snowball_is_disabled_whenever_effects_are_not_actively_snowing() {
        let running = Settings::default();
        for active_state in [State::Snowing, State::PowerSaver] {
            let m = build(
                &running,
                Context {
                    status: active_state.status(false, false),
                    ..ctx()
                },
                0,
            );
            assert!(
                has(&m, Action::Make),
                "expected Make enabled in {active_state:?}"
            );
        }
        for inactive_state in [
            State::Starting,
            State::Off,
            State::Paused,
            State::Break,
            State::Game,
            State::Thermal,
            State::FullScreen,
            State::Overview,
        ] {
            let m = build(
                &running,
                Context {
                    status: inactive_state.status(false, false),
                    ..ctx()
                },
                0,
            );
            assert!(
                !has(&m, Action::Make),
                "expected Make disabled in {inactive_state:?}"
            );
        }

        // Even if status has not transitioned yet, paused or on-break primary disables Make.
        let paused_settings = Settings {
            paused: true,
            ..Default::default()
        };
        assert!(!has(&build(&paused_settings, ctx(), 0), Action::Make));

        let mut break_settings = Settings::default();
        break_settings
            .apply_at(
                &Action::StartBreak(10).command(&break_settings).unwrap(),
                CLOCK,
            )
            .unwrap();
        assert!(!has(&build(&break_settings, ctx(), 10), Action::Make));
        assert!(!has(
            &build(
                &running,
                Context {
                    event_available: false,
                    ..ctx()
                },
                0,
            ),
            Action::Make
        ));
    }

    #[test]
    fn menu_mnemonics_never_collide_within_a_menu_level_and_escape_dynamic_ampersands() {
        fn extract_mnemonic(encoded: &[u16]) -> Option<char> {
            assert_eq!(encoded.last(), Some(&0));
            let s = String::from_utf16(&encoded[..encoded.len() - 1]).unwrap();
            let mut chars = s.chars().peekable();
            let mut found = None;
            while let Some(ch) = chars.next() {
                if ch == '&' {
                    if chars.peek() == Some(&'&') {
                        chars.next();
                    } else {
                        let accel = chars.next().expect("dangling mnemonic '&'");
                        assert!(found.is_none(), "multiple mnemonics in {s:?}");
                        found = Some(accel.to_ascii_lowercase());
                    }
                }
            }
            found
        }

        fn mnemonics(entries: &[Entry]) -> Vec<Option<char>> {
            let labels = encode_menu_labels(entries);
            let spoken = labels.iter().filter(|label| !label.is_empty());
            spoken.map(|label| extract_mnemonic(label)).collect()
        }

        fn mnemonic(text: &str, id: Option<u16>) -> Option<char> {
            mnemonics(&[Entry::Item {
                text: text.into(),
                check: Check::None,
                id,
            }])[0]
        }

        fn assert_unique_mnemonics(entries: &[Entry]) {
            let mut seen = BTreeSet::new();
            for m in mnemonics(entries).into_iter().flatten() {
                assert!(seen.insert(m), "duplicate mnemonic '{m}'");
            }
            for e in entries {
                if let Entry::Submenu { entries, .. } = e {
                    assert_unique_mnemonics(entries);
                }
            }
        }

        let base = Settings::default();
        let running = build(
            &base,
            Context {
                can_undo_remove: true,
                ..ctx()
            },
            0,
        );
        assert_unique_mnemonics(running.entries());
        assert_eq!(mnemonic("Snowing", None), None);
        assert_eq!(mnemonic("Paused for Task View", None), None);

        let visit = build(
            &base,
            Context {
                event: Event::Hesper,
                can_undo_remove: true,
                ..ctx()
            },
            0,
        );
        assert_unique_mnemonics(visit.entries());

        let mut paused_break = Settings {
            paused: true,
            ..Default::default()
        };
        paused_break
            .apply_at(
                &Action::StartBreak(30).command(&paused_break).unwrap(),
                CLOCK,
            )
            .unwrap();
        let pb = build(
            &paused_break,
            Context {
                status: State::Break.status(false, false),
                can_undo_remove: true,
                ..ctx()
            },
            14 * 60 + 30,
        );
        assert_unique_mnemonics(pb.entries());
        assert_eq!(mnemonic("Effects resume at 14:30", None), None);

        let texts = [
            "Kar yağışı",
            "Kapat",
            "İptal",
            "Kar",
            "Density — Light & Soft",
        ];
        let level = texts.map(|text| Entry::Submenu {
            text: text.into(),
            entries: Vec::new(),
        });
        let letters = [Some('k'), Some('a'), Some('p'), Some('r'), Some('d')];
        assert_eq!(mnemonics(&level), letters);
        let crowded = ["Kar Topu", "Akar", "Ara", "Çık"].map(|text| Entry::Submenu {
            text: text.into(),
            entries: Vec::new(),
        });
        let letters = [Some('t'), Some('a'), Some('r'), Some('k')];
        assert_eq!(mnemonics(&crowded), letters);
        let dynamic = &encode_menu_labels(&level)[4];
        assert_eq!(
            String::from_utf16(&dynamic[..dynamic.len() - 1]).unwrap(),
            "&Density — Light && Soft"
        );
        let escaped_only = encode_menu_text("Density — Light & Soft");
        assert_eq!(
            String::from_utf16(&escaped_only[..escaped_only.len() - 1]).unwrap(),
            "Density — Light && Soft"
        );
    }
}
