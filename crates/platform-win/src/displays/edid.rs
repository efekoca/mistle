//! Parser for the 128-byte EDID base block read from a monitor's Windows registry key.

pub(super) const EDID_BASE_BLOCK_LEN: usize = 128;

const EDID_HEADER: [u8; 8] = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
const DESCRIPTOR_OFFSETS: [usize; 4] = [54, 72, 90, 108];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EdidInfo {
    pub vendor: u16,
    pub model: u16,
    pub numeric_serial: u32,
    pub serial_string: Option<String>,
}

impl EdidInfo {
    /// Prefers the 32-bit numeric serial (matching macOS `CGDisplaySerialNumber`), falling back to
    /// a hashed `0xFF` ASCII serial descriptor when bytes 12..16 hold zero or a firmware placeholder.
    pub(super) fn effective_serial(&self) -> u32 {
        if !matches!(self.numeric_serial, 0 | 1 | 0x0101_0101 | 0xFFFF_FFFF) {
            return self.numeric_serial;
        }
        match self.serial_string.as_deref() {
            Some(s) if is_meaningful_serial(s) => super::fnv1a_32_non_zero(s.as_bytes()),
            _ => self.numeric_serial,
        }
    }
}

pub(super) fn parse_edid(bytes: &[u8]) -> Option<EdidInfo> {
    let block = bytes.get(..EDID_BASE_BLOCK_LEN)?;
    if block[..8] != EDID_HEADER || block.iter().copied().fold(0u8, u8::wrapping_add) != 0 {
        return None;
    }
    Some(EdidInfo {
        vendor: u16::from_be_bytes([block[8], block[9]]),
        model: u16::from_le_bytes([block[10], block[11]]),
        numeric_serial: u32::from_le_bytes([block[12], block[13], block[14], block[15]]),
        serial_string: parse_serial_descriptor(block),
    })
}

fn is_meaningful_serial(text: &str) -> bool {
    !text.is_empty() && !text.bytes().all(|b| b == b'0')
}

fn parse_serial_descriptor(block: &[u8]) -> Option<String> {
    let mut fallback = None;
    for offset in DESCRIPTOR_OFFSETS {
        let desc = &block[offset..offset + 18];
        if desc[..5] != [0, 0, 0, 0xFF, 0] {
            continue;
        }
        let raw = &desc[5..18];
        let end = raw
            .iter()
            .position(|&b| matches!(b, b'\n' | b'\r' | 0))
            .unwrap_or(raw.len());
        let Ok(text) = std::str::from_utf8(&raw[..end]) else {
            continue;
        };
        let text = text.trim_matches([' ', '\t']);
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
            continue;
        }
        if is_meaningful_serial(text) {
            return Some(text.to_owned());
        }
        fallback.get_or_insert_with(|| text.to_owned());
    }
    fallback
}

#[cfg(test)]
pub(super) fn sample_edid(
    vendor_be: u16,
    model_le: u16,
    numeric_serial: u32,
    serial_desc: Option<&[u8]>,
    extensions: u8,
) -> Vec<u8> {
    let mut block = vec![0u8; EDID_BASE_BLOCK_LEN];
    block[..8].copy_from_slice(&EDID_HEADER);
    block[8..10].copy_from_slice(&vendor_be.to_be_bytes());
    block[10..12].copy_from_slice(&model_le.to_le_bytes());
    block[12..16].copy_from_slice(&numeric_serial.to_le_bytes());
    // Non-serial monitor name descriptor in slot 3 (90..108) to ensure tag filtering works.
    block[90..102].copy_from_slice(&[0, 0, 0, 0xFC, 0, b'M', b'I', b'S', b'T', b'L', b'E', 0x0A]);
    if let Some(serial) = serial_desc {
        block[108..113].copy_from_slice(&[0, 0, 0, 0xFF, 0]);
        let n = serial.len().min(13);
        block[113..113 + n].copy_from_slice(&serial[..n]);
        if n < 13 {
            block[113 + n] = 0x0A;
            block[114 + n..126].fill(b' ');
        }
    }
    block[126] = extensions;
    fix_checksum(&mut block);
    block
}

#[cfg(test)]
fn fix_checksum(block: &mut [u8]) {
    block[127] = 0u8.wrapping_sub(block[..127].iter().copied().fold(0u8, u8::wrapping_add));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(vendor: u16, model: u16, serial: u32, desc: Option<&[u8]>) -> EdidInfo {
        parse_edid(&sample_edid(vendor, model, serial, desc, 0)).unwrap()
    }

    #[test]
    fn parses_edid_with_numeric_serial_and_extension_block() {
        let mut blob = sample_edid(0x10ac, 0xa15b, 0x3954_3132, Some(b"H4K9T12"), 1);
        blob.resize(256, 0);
        let info = parse_edid(&blob).expect("valid EDID base block");
        assert_eq!(info.vendor, 0x10ac);
        assert_eq!(info.model, 0xa15b);
        assert_eq!(info.numeric_serial, 0x3954_3132);
        assert_eq!(info.effective_serial(), 0x3954_3132);
        assert_eq!(info.serial_string.as_deref(), Some("H4K9T12"));
    }

    #[test]
    fn falls_back_to_descriptor_serial_for_zero_or_placeholder_numeric_serial() {
        let lg_a = parse(0x1e6d, 0x5b7f, 0x0101_0101, Some(b"304NTGY123456"));
        let lg_b = parse(0x1e6d, 0x5b7f, 0x0101_0101, Some(b"304NTGY654321"));
        let sam = parse(0x4c2d, 0x0f7a, 0, Some(b"H4ZN100001"));

        assert_eq!(lg_a.serial_string.as_deref(), Some("304NTGY123456"));
        assert_eq!(lg_b.serial_string.as_deref(), Some("304NTGY654321"));
        assert_eq!(sam.serial_string.as_deref(), Some("H4ZN100001"));
        assert_ne!(lg_a.effective_serial(), 0);
        assert_ne!(lg_a.effective_serial(), 0x0101_0101);
        assert_ne!(lg_a.effective_serial(), lg_b.effective_serial());
        assert_ne!(sam.effective_serial(), 0);

        let mut earlier = sample_edid(0x4c2d, 0x0f7a, 0, None, 0);
        earlier[72..83].copy_from_slice(&[0, 0, 0, 0xFF, 0, b'S', b'L', b'O', b'T', b'2', 0x0A]);
        earlier[83..90].fill(b' ');
        fix_checksum(&mut earlier);
        assert_eq!(
            parse_edid(&earlier).unwrap().serial_string.as_deref(),
            Some("SLOT2")
        );
    }

    #[test]
    fn ignores_blank_or_garbage_serials_and_rejects_corrupt_edid() {
        assert_eq!(
            parse(0x10ac, 0xd0e4, 0, Some(b"0000000000000")).effective_serial(),
            0
        );
        let none = sample_edid(0x10ac, 0xd0e4, 0, None, 0);
        assert_eq!(parse_edid(&none).unwrap().effective_serial(), 0);
        assert_eq!(parse_edid(&none[..127]), None);

        let mut garbage = sample_edid(0x10ac, 0xd0e4, 0, Some(&[0x01, 0x02, 0x7F]), 0);
        assert_eq!(parse_edid(&garbage).unwrap().serial_string, None);
        garbage[127] ^= 0x01;
        assert_eq!(parse_edid(&garbage), None);

        let mut bad_header = sample_edid(0x10ac, 0xd0e4, 0x1234, None, 0);
        bad_header[0] = 0xAA;
        fix_checksum(&mut bad_header);
        assert_eq!(parse_edid(&bad_header), None);
    }
}
