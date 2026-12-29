//! What the desktop says about power, motion and its lock screen, heard over D-Bus. A service that
//! isn't there counts as nothing to report.

use std::fs;
use std::path::Path;

use effects_core::power::PowerState;

#[cfg(target_os = "linux")]
pub use bus::follow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Power(PowerState),
    Session(Session),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// The user asked for less motion.
    pub reduce_motion: bool,
    pub locked: bool,
}

/// Plasma has no switch for less motion, but its animations can be turned off: then they take no
/// time at all. The number comes as text.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn takes_no_time(factor: &str) -> bool {
    factor.trim().parse::<f64>().is_ok_and(|f| f <= 0.0)
}

/// Whether graphics cards are listed in `drm`, but none on the PCI bus, as on most ARM computers.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn has_no_pci_card(drm: &Path) -> bool {
    let cards = fs::read_dir(drm).into_iter().flatten().flatten();
    let buses = cards.filter_map(|card| fs::read_link(card.path().join("device/subsystem")).ok());
    let mut buses = buses.peekable();
    buses.peek().is_some() && !buses.any(|bus| bus.ends_with("pci"))
}

#[cfg(target_os = "linux")]
mod bus {
    use std::future::{Future, poll_fn};
    use std::io::ErrorKind;
    use std::pin::Pin;
    use std::task::Poll;
    use std::thread;

    use effects_core::power::{PowerState, Thermal};
    use zbus::export::ordered_stream::{OrderedStream, PollResult};
    use zbus::message::Type;
    use zbus::zvariant::DynamicType;
    use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant, fdo};

    use super::{Change, Session, takes_no_time};
    use crate::gnome;

    const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

    struct Object {
        service: &'static str,
        path: &'static str,
        interface: &'static str,
    }

    const POWER: Object = Object {
        service: "org.freedesktop.UPower",
        path: "/org/freedesktop/UPower",
        interface: "org.freedesktop.UPower",
    };
    /// The same service under its present name and its first one, which some still use alone.
    const PROFILES: [Object; 2] = [
        Object {
            service: "org.freedesktop.UPower.PowerProfiles",
            path: "/org/freedesktop/UPower/PowerProfiles",
            interface: "org.freedesktop.UPower.PowerProfiles",
        },
        Object {
            service: "net.hadess.PowerProfiles",
            path: "/net/hadess/PowerProfiles",
            interface: "net.hadess.PowerProfiles",
        },
    ];
    /// Under the common name, and under GNOME's own.
    const LOCKS: [Object; 2] = [
        Object {
            service: "org.freedesktop.ScreenSaver",
            path: "/org/freedesktop/ScreenSaver",
            interface: "org.freedesktop.ScreenSaver",
        },
        Object {
            service: "org.gnome.ScreenSaver",
            path: "/org/gnome/ScreenSaver",
            interface: "org.gnome.ScreenSaver",
        },
    ];
    const SETTINGS: Object = Object {
        service: "org.freedesktop.portal.Desktop",
        path: "/org/freedesktop/portal/desktop",
        interface: "org.freedesktop.portal.Settings",
    };

    /// Calls `on` with the state of things now and whenever it changes, on threads of its own.
    pub fn follow(on: impl Fn(Change) + Clone + Send + 'static) {
        let say = on.clone();
        spawn("power", power(move |state| say(Change::Power(state))));
        spawn("session", session(move |state| on(Change::Session(state))));
    }

    fn spawn(name: &'static str, work: impl Future<Output = zbus::Result<()>> + Send + 'static) {
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            if let Err(e) = zbus::block_on(work) {
                eprintln!("can't follow the desktop's {name} state: {e}");
            }
        });
        if let Err(e) = thread {
            eprintln!("can't follow the desktop's {name} state: {e}");
        }
    }

    async fn power(on: impl Fn(PowerState)) -> zbus::Result<()> {
        let bus = Connection::system().await?;
        let changed = |o: &Object| (o.path, PROPERTIES, "PropertiesChanged");
        let [now, before] = &PROFILES;
        let signals = [changed(&POWER), changed(now), changed(before)];
        let mut news = listen(&bus, &signals).await?;
        let mut told = None;
        loop {
            let mut profile = property::<String>(&bus, now, "ActiveProfile").await;
            if profile.is_none() {
                profile = property(&bus, before, "ActiveProfile").await;
            }
            let state = PowerState {
                on_battery: property(&bus, &POWER, "OnBattery").await.unwrap_or(false),
                low_power: profile.is_some_and(|p| p == "power-saver"),
                // Nothing says it for every machine.
                thermal: Thermal::Nominal,
            };
            if told.replace(state) != Some(state) {
                on(state);
            }
            heard(&mut news).await?;
        }
    }

    async fn session(on: impl Fn(Session)) -> zbus::Result<()> {
        let bus = Connection::session().await?;
        let lock = &LOCKS[usize::from(gnome::here())];
        let signals = [
            (lock.path, lock.interface, "ActiveChanged"),
            (SETTINGS.path, SETTINGS.interface, "SettingChanged"),
        ];
        let mut news = listen(&bus, &signals).await?;
        let mut told = None;
        loop {
            let reduced = setting(&bus, "org.freedesktop.appearance", "reduced-motion").await;
            let speed = setting(&bus, "org.kde.kdeglobals.KDE", "AnimationDurationFactor").await;
            let moves = setting(&bus, "org.gnome.desktop.interface", "enable-animations").await;
            let state = Session {
                reduce_motion: reduced.is_some_and(|v| v == "1")
                    || speed.is_some_and(|v| takes_no_time(&v))
                    || moves.is_some_and(|v| v == "false"),
                locked: call(&bus, lock, "GetActive", &()).await.unwrap_or(false),
            };
            if told.replace(state) != Some(state) {
                on(state);
            }
            heard(&mut news).await?;
        }
    }

    /// All signals named by path, interface and member.
    async fn listen(
        bus: &Connection,
        signals: &[(&'static str, &'static str, &'static str)],
    ) -> zbus::Result<MessageStream> {
        let news = MessageStream::from(bus);
        let daemon = fdo::DBusProxy::new(bus).await?;
        for &(path, interface, member) in signals {
            let rule = MatchRule::builder()
                .msg_type(Type::Signal)
                .path(path)
                .interface(interface)
                .member(member)
                .build()?;
            daemon.add_match_rule(rule).await?;
        }
        Ok(news)
    }

    /// Waits for the next signal, and takes all that has come by then: the replies to our own
    /// questions pass by too, and with too many waiting the bus would read no more.
    async fn heard(news: &mut MessageStream) -> zbus::Result<()> {
        let mut signal = false;
        poll_fn(|cx| {
            loop {
                match Pin::new(&mut *news).poll_next_before(cx, None) {
                    Poll::Ready(PollResult::Item { data, .. }) => {
                        signal |= data?.message_type() == Type::Signal;
                    }
                    Poll::Ready(_) => {
                        let gone = std::io::Error::from(ErrorKind::BrokenPipe);
                        return Poll::Ready(Err(zbus::Error::InputOutput(gone.into())));
                    }
                    Poll::Pending if signal => return Poll::Ready(Ok(())),
                    Poll::Pending => return Poll::Pending,
                }
            }
        })
        .await
    }

    async fn call<T>(
        bus: &Connection,
        object: &Object,
        method: &str,
        body: &(impl serde::Serialize + DynamicType),
    ) -> Option<T>
    where
        T: serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        let Object {
            service,
            path,
            interface,
        } = *object;
        let reply = bus.call_method(Some(service), path, Some(interface), method, body);
        reply.await.ok()?.body().deserialize().ok()
    }

    async fn property<T: TryFrom<OwnedVariant>>(
        bus: &Connection,
        object: &Object,
        name: &str,
    ) -> Option<T> {
        let properties = Object {
            interface: PROPERTIES,
            ..*object
        };
        let value: OwnedVariant = call(bus, &properties, "Get", &(object.interface, name)).await?;
        T::try_from(value).ok()
    }

    /// A setting as text, whatever its type.
    async fn setting(bus: &Connection, group: &str, key: &str) -> Option<String> {
        let value: Option<OwnedVariant> = call(bus, &SETTINGS, "ReadOne", &(group, key)).await;
        let value = match value {
            Some(value) => value,
            // Older portals have only this one.
            None => call(bus, &SETTINGS, "Read", &(group, key)).await?,
        };
        text(&value)
    }

    fn text(value: &Variant<'_>) -> Option<String> {
        match value {
            Variant::Variant(value) => text(value),
            Variant::Bool(b) => Some(b.to_string()),
            Variant::Str(s) => Some(s.to_string()),
            Variant::U32(n) => Some(n.to_string()),
            Variant::I32(n) => Some(n.to_string()),
            Variant::F64(n) => Some(n.to_string()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_animations_that_take_no_time_count_as_less_motion() {
        for (factor, still) in [("0", true), ("0.0", true), ("0.5", false), ("", false)] {
            assert_eq!(takes_no_time(factor), still, "{factor:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_machine_counts_as_one_without_a_pci_card_only_when_it_has_others() {
        let drm = std::env::temp_dir().join(format!("mistle-drm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&drm);
        assert!(!has_no_pci_card(&drm));
        fs::create_dir_all(&drm).unwrap();
        fs::write(drm.join("version"), "drm").unwrap();
        for (card, bus, without) in [("card0", "platform", true), ("card1", "pci", false)] {
            let device = drm.join(card).join("device");
            fs::create_dir_all(&device).unwrap();
            let bus = Path::new("../../../../bus").join(bus);
            std::os::unix::fs::symlink(bus, device.join("subsystem")).unwrap();
            assert_eq!(has_no_pci_card(&drm), without, "{card}");
        }
        fs::remove_dir_all(drm).unwrap();
    }
}
