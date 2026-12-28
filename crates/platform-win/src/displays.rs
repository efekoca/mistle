//! Monitors, their DPI scale, stable EDID/connector identity and work areas, and the taskbar.

#[cfg(any(windows, test))]
mod edid;
#[cfg(windows)]
mod win;

use effects_core::screens::{Display, DisplayKeys};

#[cfg(any(windows, test))]
use crate::displays::edid::EdidInfo;
use crate::geometry::Monitor;

#[cfg(windows)]
pub(crate) use win::{hide_taskbar, query_with_names, taskbar, taskbar_hides, taskbar_shows};
#[cfg(windows)]
pub use win::{monitors, query, taskbars};

#[cfg(any(windows, test))]
fn normalize_device_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('\0').trim();
    match trimmed.strip_prefix(r"\??\") {
        Some(rest) => format!(r"\\?\{}", rest.to_ascii_lowercase()),
        None => trimmed.to_ascii_lowercase(),
    }
}

/// Windows reports this stand-in for about a second while a display wakes.
#[cfg(any(windows, test))]
fn is_placeholder(gdi_device_name: &str) -> bool {
    gdi_device_name.eq_ignore_ascii_case("WinDisc")
}

#[cfg(any(windows, test))]
pub(crate) fn fnv1a_32_non_zero(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(0x811c_9dc5u32, |h, &b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
        .max(1)
}

#[cfg(any(windows, test))]
fn fnv1a_64_non_zero(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
        .max(1)
}

/// Active `QueryDisplayConfig` target path plus optional raw EDID from SetupAPI.
#[cfg(any(windows, test))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TargetPath {
    gdi_device_name: String,
    friendly_name: String,
    name_from_edid: bool,
    /// Raw `(edidManufactureId, edidProductCodeId)` when `edidIdsValid` is set.
    edid_ids: Option<(u16, u16)>,
    internal: bool,
    adapter: (i32, u32),
    /// WDDM VidPN target ID (`DISPLAYCONFIG_PATH_TARGET_INFO::id`).
    target_id: u32,
    monitor_device_path: String,
    edid: Option<EdidInfo>,
}

#[cfg(any(windows, test))]
fn update_targets(active: &mut Vec<TargetPath>, next: Option<Vec<TargetPath>>) {
    if let Some(mut paths) = next {
        for path in &mut paths {
            path.recover_identity(active);
        }
        *active = paths;
    }
}

#[cfg(any(windows, test))]
impl TargetPath {
    // A blank PnP path loses both the serial and the path hash used to split twins.
    fn recover_identity(&mut self, previous: &[Self]) {
        if self.edid.is_some() {
            return;
        }
        let Some(old) = previous
            .iter()
            .find(|p| p.adapter == self.adapter && p.target_id == self.target_id)
        else {
            return;
        };
        let old_ids = old
            .edid_ids
            .or_else(|| old.edid.as_ref().map(|e| (e.vendor.to_be(), e.model)));
        if self.edid_ids.zip(old_ids).is_some_and(|(a, b)| a != b)
            || (!self.monitor_device_path.is_empty()
                && normalize_device_path(&self.monitor_device_path)
                    != normalize_device_path(&old.monitor_device_path))
        {
            return;
        }
        // A failed target-name query also omits which member of a clone is the panel.
        if self.monitor_device_path.is_empty()
            && self.edid_ids.is_none()
            && self.friendly_name.is_empty()
            && !self.internal
            && !self.name_from_edid
        {
            self.internal = old.internal;
            self.name_from_edid = old.name_from_edid;
            self.friendly_name.clone_from(&old.friendly_name);
        }
        self.edid.clone_from(&old.edid);
        self.edid_ids = self.edid_ids.or(old.edid_ids);
        if self.monitor_device_path.is_empty() {
            self.monitor_device_path
                .clone_from(&old.monitor_device_path);
        }
    }

    fn to_display(&self, fallback_handle: u64) -> Display {
        let stable_path = [&self.monitor_device_path, &self.gdi_device_name]
            .into_iter()
            .map(|p| normalize_device_path(p))
            .find(|p| !p.is_empty());

        let id = match stable_path.as_deref() {
            Some(path) => fnv1a_32_non_zero(path.as_bytes()),
            None if self.target_id != 0 => self.target_id,
            None => fallback_handle as u32,
        };

        // DisplayConfig stores EDID bytes 8..10 verbatim in memory; convert to big-endian PnP ID
        // so `vendor` matches `EdidInfo::vendor` and macOS `CGDisplayVendorNumber`.
        let (vendor, model, serial) = match (self.edid_ids, self.edid.as_ref()) {
            (Some((raw_vendor, model)), edid) if raw_vendor != 0 => (
                u32::from(u16::from_be(raw_vendor)),
                u32::from(model),
                edid.map_or(0, EdidInfo::effective_serial),
            ),
            (_, Some(edid)) if edid.vendor != 0 => (
                u32::from(edid.vendor),
                u32::from(edid.model),
                edid.effective_serial(),
            ),
            // Virtual/remote displays without EDID use vendor 0 so keys start with `0-`.
            _ => match stable_path.as_deref() {
                Some(path) => {
                    let hash = fnv1a_64_non_zero(path.as_bytes());
                    (0, (hash >> 32) as u32, hash as u32)
                }
                None => (0, 0, 0),
            },
        };

        // `target_id` distinguishes every physical connector on an adapter across reboots, unlike
        // `connectorInstance` which is 0 for every singleton connector type.
        Display {
            vendor,
            model,
            serial,
            unit: self.target_id,
            id,
        }
    }
}

#[cfg(any(windows, test))]
const BUILT_IN_DISPLAY_NAME: &str = "Built-in Display";

#[cfg(any(windows, test))]
fn is_generic_monitor_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("Generic PnP Monitor") || name.eq_ignore_ascii_case("Generic Monitor")
}

/// Pick identity and name from the same target, independent of `QueryDisplayConfig` path order:
/// valid EDID beats no-EDID, internal panels beat external outputs, then lowest identity tuple.
#[cfg(any(windows, test))]
fn select_display_for_gdi_device(
    gdi: &str,
    paths: &[TargetPath],
    fallback_handle: u64,
) -> (Display, String) {
    let selected = paths
        .iter()
        .filter(|p| p.gdi_device_name.eq_ignore_ascii_case(gdi))
        .map(|p| (p, p.to_display(fallback_handle)))
        .min_by_key(|&(path, d)| {
            (
                d.vendor == 0,
                !path.internal,
                d.unit,
                d.vendor,
                d.model,
                d.serial,
                d.id,
            )
        });
    let Some((path, display)) = selected else {
        let fallback = TargetPath {
            gdi_device_name: gdi.to_owned(),
            ..Default::default()
        };
        return (fallback.to_display(fallback_handle), String::new());
    };
    let trimmed = path.friendly_name.trim();
    let name = if path.internal {
        if !path.name_from_edid || trimmed.is_empty() || is_generic_monitor_name(trimmed) {
            BUILT_IN_DISPLAY_NAME.to_owned()
        } else {
            trimmed.to_owned()
        }
    } else {
        trimmed.to_owned()
    };
    (display, name)
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyedMonitor {
    pub monitor: Monitor,
    pub key: String,
}

pub(crate) fn screen_name(monitors: &[KeyedMonitor], names: &[String], index: usize) -> String {
    let Some(name) = names.get(index).filter(|n| !n.is_empty()) else {
        return format!("Display {}", index + 1);
    };
    // Home numbers twins by key so changing the primary display keeps their labels stable.
    let earlier = monitors
        .iter()
        .zip(names)
        .filter(|(m, n)| *n == name && m.key < monitors[index].key)
        .count();
    if earlier == 0 {
        name.clone()
    } else {
        format!("{name} ({})", earlier + 1)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMonitors {
    pub monitors: Vec<KeyedMonitor>,
    pub display_keys: DisplayKeys,
    pub changed: bool,
}

impl ResolvedMonitors {
    pub fn displays(&self) -> Vec<Display> {
        self.monitors.iter().map(|m| m.monitor.display).collect()
    }

    pub fn keys(&self) -> Vec<&str> {
        self.monitors.iter().map(|m| m.key.as_str()).collect()
    }
}

pub fn resolve_monitor_keys(
    previous_keys: &DisplayKeys,
    before: &[Display],
    monitors: &[Monitor],
) -> ResolvedMonitors {
    let now: Vec<Display> = monitors.iter().map(|m| m.display).collect();
    let mut display_keys = previous_keys.clone();
    let keys = display_keys.resolve(before, &now);
    for (display, key) in now.iter().zip(&keys) {
        if display.serial == 0 {
            display_keys.note_place(key, display.id);
        }
    }
    let changed = display_keys != *previous_keys;
    let monitors = monitors
        .iter()
        .copied()
        .zip(keys)
        .map(|(monitor, key)| KeyedMonitor { monitor, key })
        .collect();
    ResolvedMonitors {
        monitors,
        display_keys,
        changed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::displays::edid::{parse_edid, sample_edid};
    use crate::geometry::PixelRect;

    fn edid(vendor: u16, model: u16, serial: u32, desc: Option<&[u8]>) -> EdidInfo {
        parse_edid(&sample_edid(vendor, model, serial, desc, 0)).unwrap()
    }

    fn mon(handle: u64, x: i32, w: i32, h: i32, gdi: &str, paths: &[TargetPath]) -> Monitor {
        let frame = PixelRect::from_xywh(x, 0, w, h);
        Monitor {
            handle,
            frame,
            work_area: frame,
            scale: 1.0,
            dpi_confirmed: true,
            primary: x == 0,
            display: select_display_for_gdi_device(gdi, paths, handle).0,
        }
    }

    fn path(gdi: &str, target_id: u32, info: EdidInfo) -> TargetPath {
        TargetPath {
            gdi_device_name: gdi.to_owned(),
            friendly_name: String::new(),
            name_from_edid: false,
            edid_ids: Some((info.vendor.to_be(), info.model)),
            internal: false,
            adapter: (0, 0),
            target_id,
            monitor_device_path: format!(r"\\?\DISPLAY#{:04X}#UID{target_id}", info.vendor),
            edid: Some(info),
        }
    }

    fn resolve(prev: Option<&ResolvedMonitors>, mons: &[Monitor]) -> ResolvedMonitors {
        match prev {
            Some(p) => resolve_monitor_keys(&p.display_keys, &p.displays(), mons),
            None => resolve_monitor_keys(&DisplayKeys::default(), &[], mons),
        }
    }

    #[test]
    fn missing_edid_keeps_each_active_targets_serial_and_path_hash() {
        let mut a = path("A", 1, edid(0x6b3, 0x2401, 0, Some(b"AAA")));
        let mut b = path("B", 1, edid(0x6b3, 0x2401, 0, Some(b"BBB")));
        b.adapter = (0, 1);
        b.monitor_device_path.push_str("#B");
        let original = [a.clone(), b.clone()];
        let displays = |paths: &[TargetPath]| {
            [
                mon(10, 0, 1920, 1080, "A", paths),
                mon(20, 1920, 1920, 1080, "B", paths),
            ]
        };
        let before = resolve(None, &displays(&original));
        assert_ne!(before.keys()[0], before.keys()[1]);
        a.edid = None;
        a.monitor_device_path.clear();
        b.edid = None;
        b.edid_ids = None;
        let mut active = Vec::from(original);
        update_targets(&mut active, Some(vec![b.clone(), a.clone()]));
        update_targets(&mut active, None);
        update_targets(&mut active, Some(vec![a, b]));
        assert_eq!(resolve(Some(&before), &displays(&active)), before);
    }

    #[test]
    fn a_swap_unplug_or_valid_serialless_edid_supersedes_the_old_identity() {
        let old = path("A", 1, edid(1, 2, 123, None));
        let previous = std::slice::from_ref(&old);
        for serial in [456, 0] {
            let mut replacement = path("A", 1, edid(1, 2, serial, None));
            replacement.recover_identity(previous);
            assert_eq!(replacement.to_display(10).serial, serial);
        }
        let mut blank = old.clone();
        blank.edid = None;
        blank.monitor_device_path.clear();
        let mut swapped = blank.clone();
        swapped.edid_ids = Some((1u16.to_be(), 3));
        swapped.recover_identity(previous);
        assert_eq!(swapped.to_display(10).serial, 0);
        let mut changed_path = blank.clone();
        changed_path.monitor_device_path = "new".into();
        changed_path.recover_identity(previous);
        assert_eq!(changed_path.to_display(10).serial, 0);
        let mut active = vec![old];
        update_targets(&mut active, Some(vec![]));
        update_targets(&mut active, Some(vec![blank]));
        assert_eq!(active[0].to_display(10).serial, 0);
    }

    #[test]
    fn only_the_stand_in_for_a_waking_display_is_left_out() {
        assert!(is_placeholder("WinDisc"));
        assert!(is_placeholder("WINDISC"));
        assert!(!is_placeholder(r"\\.\DISPLAY1"));
        assert!(!is_placeholder(""));
    }

    #[test]
    fn friendly_name_follows_the_selected_target_and_names_generic_internal_panels_built_in() {
        let mut external = path("GDI", 1, edid(1, 2, 3, None));
        external.friendly_name = "  Écran 4K  ".into();
        let select = |paths: &[TargetPath]| select_display_for_gdi_device("gdi", paths, 1);
        assert_eq!(select(&[]).1, "");
        assert_eq!(select(std::slice::from_ref(&external)).1, "Écran 4K");

        let mut panel = path("GDI", 2, edid(4, 5, 6, None));
        panel.internal = true;
        panel.friendly_name = "Panel".into();
        assert_eq!(
            select(&[external.clone(), panel.clone()]).1,
            "Built-in Display"
        );

        panel.name_from_edid = true;
        for generic in [
            "",
            "   ",
            "Generic PnP Monitor",
            "  generic pnp monitor  ",
            "Generic Monitor",
            "GENERIC MONITOR",
        ] {
            panel.friendly_name = generic.into();
            assert_eq!(
                select(&[external.clone(), panel.clone()]).1,
                "Built-in Display",
                "internal panel with EDID name {generic:?}"
            );
        }

        panel.friendly_name = "Panel".into();
        let expected = (panel.to_display(1), "Panel".to_owned());
        assert_eq!(select(&[external.clone(), panel.clone()]), expected);
        assert_eq!(select(&[panel, external.clone()]), expected);
        external.friendly_name = "  ".into();
        assert_eq!(select(&[external]).1, "");
    }

    #[test]
    fn screen_names_number_twins_by_key_and_unnamed_displays_by_position() {
        let monitor = mon(1, 0, 1920, 1080, "GDI", &[]);
        let monitors = ["c", "d", "a", "b", "e", "f"].map(|key| KeyedMonitor {
            monitor,
            key: key.into(),
        });
        let names = ["Studio", "", "Studio", "Studio", "Projector"].map(String::from);
        let labels: Vec<_> = (0..monitors.len())
            .map(|i| screen_name(&monitors, &names, i))
            .collect();
        assert_eq!(
            labels,
            [
                "Studio (3)",
                "Display 2",
                "Studio",
                "Studio (2)",
                "Projector",
                "Display 6"
            ]
        );
    }

    #[test]
    fn edid_manufacturer_normalization_and_display_fields_match_mac_format() {
        // Dell "DEL" is [0x10, 0xAC] in EDID bytes 8..10 -> 0x10ac big-endian.
        let mut p = path(
            r"\\.\DISPLAY1",
            0x40100,
            edid(0x10ac, 0xa15b, 0x4142_4344, Some(b"H4K9T12")),
        );
        p.edid_ids = Some((u16::from_le_bytes([0x10, 0xAC]), 0xa15b));
        let m = mon(1, 0, 3840, 2160, r"\\.\DISPLAY1", &[p]);
        assert_eq!(
            (
                m.display.vendor,
                m.display.model,
                m.display.serial,
                m.display.unit
            ),
            (0x10ac, 0xa15b, 0x4142_4344, 0x40100)
        );
        assert_ne!(m.display.id, 0);

        let r = resolve(None, &[m]);
        assert_eq!(r.keys(), ["10ac-a15b-41424344"]);
        assert!(!r.changed);
    }

    #[test]
    fn two_identical_monitors_with_edid_serials_survive_port_swap_and_resolution_change() {
        let a = edid(0x1e6d, 0x5b7f, 0x0101_0101, Some(b"304NTGY111111"));
        let b = edid(0x1e6d, 0x5b7f, 0x0101_0101, Some(b"304NTGY222222"));
        let p0 = [
            path(r"\\.\DISPLAY1", 0x40100, a.clone()),
            path(r"\\.\DISPLAY2", 0x40101, b.clone()),
        ];
        let m0 = [
            mon(10, 0, 3840, 2160, r"\\.\DISPLAY1", &p0),
            mon(20, 3840, 3840, 2160, r"\\.\DISPLAY2", &p0),
        ];

        let r0 = resolve(None, &m0);
        let (key_a, key_b) = (r0.monitors[0].key.clone(), r0.monitors[1].key.clone());
        assert_ne!(key_a, key_b);
        assert!(key_a.starts_with("1e6d-5b7f-") && key_b.starts_with("1e6d-5b7f-"));
        assert!(!r0.changed);

        // Unplug B, then re-plug B on another port with a different resolution, GDI name and handle.
        let r1 = resolve(Some(&r0), &[m0[0]]);
        assert_eq!(r1.keys(), [key_a.as_str()]);

        let p2 = [p0[0].clone(), path(r"\\.\DISPLAY3", 0x40200, b.clone())];
        let m2 = [
            mon(10, 0, 2560, 1440, r"\\.\DISPLAY1", &p2),
            mon(99, -1920, 1920, 1080, r"\\.\DISPLAY3", &p2),
        ];
        let r2 = resolve(Some(&r1), &m2);
        assert_eq!(r2.keys(), [key_a.as_str(), key_b.as_str()]);

        // Swap ports completely: both keep their own keys.
        let p3 = [
            path(r"\\.\DISPLAY1", 0x40100, b),
            path(r"\\.\DISPLAY2", 0x40101, a),
        ];
        let m3 = [
            mon(31, 0, 3840, 2160, r"\\.\DISPLAY1", &p3),
            mon(32, 3840, 3840, 2160, r"\\.\DISPLAY2", &p3),
        ];
        assert_eq!(
            resolve(Some(&r2), &m3).keys(),
            [key_b.as_str(), key_a.as_str()]
        );
    }

    #[test]
    fn two_identical_serial_less_monitors_stay_separate_across_unplug_replug_and_reboot() {
        let no_serial = edid(0x10ac, 0xd0e4, 0, None);
        let paths = [
            path(r"\\.\DISPLAY1", 0x40100, no_serial.clone()),
            path(r"\\.\DISPLAY2", 0x40200, no_serial.clone()),
        ];
        let mon_hdmi = mon(1, 0, 2560, 1440, r"\\.\DISPLAY1", &paths);
        let mon_dp = mon(2, 2560, 2560, 1440, r"\\.\DISPLAY2", &paths);

        let r0 = resolve(None, &[mon_hdmi, mon_dp]);
        assert!(r0.changed);
        assert_eq!(r0.keys(), ["10ac-d0e4-0", "10ac-d0e4-0-u40200"]);

        // Persist DisplayKeys across a simulated reboot (new handles, reversed order).
        let dir =
            std::env::temp_dir().join(format!("mistle-win-display-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings_path = dir.join("settings.json");
        effects_core::Settings {
            display_keys: r0.display_keys.clone(),
            ..Default::default()
        }
        .save(&settings_path)
        .unwrap();
        let saved = effects_core::Settings::load(&settings_path).display_keys;
        let _ = std::fs::remove_dir_all(&dir);

        let reboot_hdmi = Monitor {
            handle: 101,
            ..mon_hdmi
        };
        let reboot_dp = Monitor {
            handle: 202,
            ..mon_dp
        };
        let r_reboot = resolve_monitor_keys(&saved, &[], &[reboot_dp, reboot_hdmi]);
        assert!(!r_reboot.changed);
        assert_eq!(r_reboot.keys(), ["10ac-d0e4-0-u40200", "10ac-d0e4-0"]);

        // Unplugging primary twin must not let the remaining twin steal its key.
        let r_unplug = resolve(Some(&r_reboot), &[reboot_dp]);
        assert_eq!(r_unplug.keys(), ["10ac-d0e4-0-u40200"]);

        // Re-plugging into a third port assigns a fresh suffix without colliding.
        let p3 = [path(r"\\.\DISPLAY3", 0x40300, no_serial.clone())];
        let mon_p3 = mon(303, 5120, 2560, 1440, r"\\.\DISPLAY3", &p3);
        let r_p3 = resolve(Some(&r_unplug), &[reboot_dp, mon_p3]);
        assert_eq!(r_p3.keys(), ["10ac-d0e4-0-u40200", "10ac-d0e4-0-u40300"]);

        // Two GPUs reusing target_id = 1 still separate via hashed device path.
        let mut p_igpu = path(r"\\.\DISPLAY1", 1, no_serial.clone());
        p_igpu.monitor_device_path = r"\\?\DISPLAY#DEL#igpu".into();
        let mut p_dgpu = path(r"\\.\DISPLAY2", 1, no_serial);
        p_dgpu.monitor_device_path = r"\\?\DISPLAY#DEL#dgpu".into();
        let gpu_paths = [p_igpu, p_dgpu];
        let igpu = mon(1, 0, 1920, 1080, r"\\.\DISPLAY1", &gpu_paths);
        let dgpu = mon(2, 1920, 1920, 1080, r"\\.\DISPLAY2", &gpu_paths);
        let multi = resolve(None, &[igpu, dgpu]);
        assert!(multi.changed);
        assert_ne!(multi.monitors[0].key, multi.monitors[1].key);
        let multi_rev = resolve_monitor_keys(&multi.display_keys, &[], &[dgpu, igpu]);
        assert_eq!(
            multi_rev.keys(),
            [
                multi.monitors[1].key.as_str(),
                multi.monitors[0].key.as_str()
            ]
        );
    }

    #[test]
    fn single_monitor_without_serial_keeps_its_key_when_replugged_into_another_port() {
        let no_serial = edid(0x10ac, 0xd0e4, 0, None);
        let p1 = [path(r"\\.\DISPLAY1", 0x40100, no_serial.clone())];
        let p2 = [path(r"\\.\DISPLAY1", 0x40200, no_serial)];
        let r1 = resolve(None, &[mon(1, 0, 2560, 1440, r"\\.\DISPLAY1", &p1)]);
        let r2 = resolve(Some(&r1), &[mon(2, 0, 2560, 1440, r"\\.\DISPLAY1", &p2)]);
        assert_eq!(r1.keys(), ["10ac-d0e4-0"]);
        assert_eq!(r2.keys(), ["10ac-d0e4-0"]);
        // What follows it is only the note of where it was last.
        let place = |r: &ResolvedMonitors| r.display_keys.place("10ac-d0e4-0");
        assert_eq!(place(&r2), Some(r2.monitors[0].monitor.display.id));
        assert_ne!(place(&r1), place(&r2));
    }

    #[test]
    fn monitor_without_edid_uses_stable_device_path_key_across_case_and_prefix_changes() {
        let v_a = TargetPath {
            gdi_device_name: r"\\.\DISPLAY1".into(),
            target_id: 256,
            monitor_device_path: r"\\?\DISPLAY#VDD0001#1&2A3B&0&UID256#{GUID}".into(),
            ..Default::default()
        };
        let v_a2 = TargetPath {
            gdi_device_name: r"\\.\DISPLAY2".into(),
            monitor_device_path: r"\??\display#vdd0001#1&2a3b&0&uid256#{guid}".into(),
            ..v_a.clone()
        };
        let v_b = TargetPath {
            target_id: 257,
            monitor_device_path: r"\\?\DISPLAY#VDD0002#1&2A3B&0&UID257#{GUID}".into(),
            ..v_a.clone()
        };

        let r_a1 = resolve(None, &[mon(1, 0, 1920, 1080, r"\\.\DISPLAY1", &[v_a])]);
        let r_a2 = resolve(None, &[mon(2, 0, 2560, 1440, r"\\.\DISPLAY2", &[v_a2])]);
        let r_b = resolve(None, &[mon(3, 0, 1920, 1080, r"\\.\DISPLAY1", &[v_b])]);

        assert_eq!(r_a1.keys(), r_a2.keys());
        assert!(r_a1.monitors[0].key.starts_with("0-"));
        assert_ne!(r_a1.monitors[0].key, "0-0-0");
        assert_ne!(r_a1.monitors[0].key, r_b.monitors[0].key);

        // RDP / DisplayConfig-less fallback hashes the GDI device name case-insensitively.
        let rdp1 = mon(10, 0, 1920, 1080, r"\\.\DISPLAY1", &[]);
        let rdp1_case = mon(99, 0, 1280, 720, r"\\.\display1", &[]);
        let rdp2 = mon(20, 1920, 1920, 1080, r"\\.\DISPLAY2", &[]);
        assert_eq!(rdp1.display, rdp1_case.display);
        assert_ne!(rdp1.display, rdp2.display);
        let r_rdp = resolve(None, &[rdp1, rdp2]);
        assert_ne!(r_rdp.monitors[0].key, r_rdp.monitors[1].key);
        assert!(r_rdp.monitors[0].key.starts_with("0-"));
    }

    #[test]
    fn mirrored_cloned_outputs_pick_a_deterministic_key_regardless_of_path_order() {
        let mut laptop = path(r"\\.\DISPLAY1", 0x40500, edid(0x09e5, 0x08a1, 0, None));
        laptop.internal = true;
        let projector = path(
            r"\\.\DISPLAY1",
            0x40100,
            edid(0x4d79, 0x1234, 0x9988_7766, None),
        );
        let side = path(
            r"\\.\DISPLAY2",
            0x40200,
            edid(0x10ac, 0xa15b, 0x5544_3322, None),
        );

        let solo = mon(
            1,
            0,
            1920,
            1200,
            r"\\.\DISPLAY1",
            std::slice::from_ref(&laptop),
        );
        let order_a = [laptop.clone(), projector.clone(), side.clone()];
        let order_b = [projector.clone(), laptop, side];
        let m_a = mon(1, 0, 1920, 1080, r"\\.\DISPLAY1", &order_a);
        let m_b = mon(1, 0, 1920, 1080, r"\\.\DISPLAY1", &order_b);
        let m_side = mon(2, 1920, 3840, 2160, r"\\.\DISPLAY2", &order_a);

        // Internal panel beats external projector despite higher target_id.
        assert_eq!(m_a.display, solo.display);
        assert_eq!(m_b.display, solo.display);

        // A failed target-name query leaves only the source, adapter and target ID.
        let mut active = order_a.to_vec();
        let mut next = active.clone();
        next[0] = TargetPath {
            adapter: active[0].adapter,
            target_id: active[0].target_id,
            gdi_device_name: active[0].gdi_device_name.clone(),
            ..Default::default()
        };
        update_targets(&mut active, Some(next));
        assert_eq!(
            mon(1, 0, 1920, 1080, r"\\.\DISPLAY1", &active).display,
            solo.display
        );

        let r_solo = resolve(None, &[solo]);
        let r_a = resolve(Some(&r_solo), &[m_a, m_side]);
        let r_b = resolve(Some(&r_solo), &[m_b, m_side]);
        assert_eq!(r_a.keys(), ["9e5-8a1-0", "10ac-a15b-55443322"]);
        assert_eq!(r_b.keys(), r_a.keys());

        // External-only clones prefer valid EDID over no-EDID, then lowest target_id.
        let ext_high = path(
            r"\\.\DISPLAY1",
            0x40900,
            edid(0x10ac, 0xa15b, 0x1122_3344, None),
        );
        let no_edid = TargetPath {
            gdi_device_name: r"\\.\DISPLAY1".into(),
            target_id: 1,
            monitor_device_path: r"\\?\DISPLAY#CAP#0".into(),
            ..Default::default()
        };
        let ext_a = select_display_for_gdi_device(
            r"\\.\DISPLAY1",
            &[no_edid.clone(), ext_high.clone(), projector.clone()],
            1,
        );
        let ext_b = select_display_for_gdi_device(
            r"\\.\DISPLAY1",
            &[projector.clone(), no_edid, ext_high],
            1,
        );
        assert_eq!(ext_a.0, projector.to_display(1));
        assert_eq!(ext_b, ext_a);

        // Identical Display structs still get unique keys via ordinal fallback.
        assert_eq!(
            resolve(None, &[m_a, m_b]).keys(),
            ["9e5-8a1-0", "9e5-8a1-0-n1"]
        );
    }
}
