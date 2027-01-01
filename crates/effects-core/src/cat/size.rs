//! How large the user wants the cat and the Cozy Box, in percent of her rig.
use std::ops::RangeInclusive;

/// Any smaller, and a new snowball is too large to hug.
pub const SIZES: RangeInclusive<u16> = 80..=200;

pub fn valid_size(percent: u16) -> bool {
    SIZES.contains(&percent) && percent.is_multiple_of(5)
}

#[cfg(test)]
mod tests {
    use crate::{Settings, ipc::Command};

    #[test]
    fn only_a_size_she_can_have_is_taken() {
        let mut settings = Settings::default();
        assert_eq!(settings.cat_size(), 100);
        for percent in super::SIZES.step_by(5) {
            settings.apply(&Command::SetCatSize { percent }).unwrap();
            settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
            assert_eq!(settings.cat_size(), percent);
        }
        for bad in ["-5", "0", "75", "101", "205", "150.5", "null", r#""100""#] {
            let command = format!(r#"{{"type":"set_cat_size","percent":{bad}}}"#);
            let taken = Command::parse(&command).and_then(|c| settings.apply(&c));
            assert!(taken.is_err(), "{bad}");
            assert_eq!(settings.cat_size(), 200);

            let mut disk = serde_json::to_value(&settings).unwrap();
            disk["cat_size"] = serde_json::from_str(bad).unwrap();
            let read: Settings = serde_json::from_value(disk).unwrap();
            assert_eq!(read.cat_size(), 100, "{bad}");
        }
    }
}
