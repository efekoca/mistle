//! What tells one screen from another: who made it and which one it is, not where it is plugged in.

use effects_core::screens::Display;

fn number(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// The compositor tells no serial number, so twins are told apart by their connectors.
pub fn display(make: &str, model: &str, connector: &str) -> Display {
    let nameless = make.is_empty() && model.is_empty();
    Display {
        vendor: number(make),
        model: number(if nameless { connector } else { model }),
        serial: 0,
        unit: number(connector),
        id: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::screens::DisplayKeys;

    #[test]
    fn a_screen_is_known_on_another_connector_and_beside_its_twin() {
        let mut known = DisplayKeys::default();
        let laptop = display("BOE", "0x0BCA", "eDP-1");
        let first = display("Dell Inc.", "U2720Q", "DP-1");
        let keys = known.resolve(&[], &[laptop, first]);
        let moved = display("Dell Inc.", "U2720Q", "HDMI-A-1");
        assert_eq!(known.resolve(&[], &[moved, laptop]), [&*keys[1], &keys[0]]);
        assert!(known.is_empty(), "nothing had to be remembered");

        let twin = display("Dell Inc.", "U2720Q", "DP-2");
        let both = known.resolve(&[laptop, first], &[twin, laptop, first]);
        assert_eq!([&both[1], &both[2]], [&keys[0], &keys[1]]);
        assert_ne!(both[0], keys[1]);
        assert_eq!(known.resolve(&[], &[twin]), [&*both[0]]);
    }

    #[test]
    fn screens_without_a_maker_go_by_their_connectors() {
        let displays = [display("", "", "Virtual-0"), display("", "", "Virtual-1")];
        let keys = DisplayKeys::default().resolve(&[], &displays);
        assert_ne!(keys[0], keys[1]);
        assert!(!keys[1].contains("-u"), "each is its own kind: {}", keys[1]);
    }
}
