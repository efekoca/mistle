//! Minimal Win32 `.res` writer for icon and version resources.

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;

const LANG_EN_US: u16 = 0x0409;
const CODEPAGE_UNICODE: u16 = 0x04B0;

const MEM_ICON: u16 = 0x1010; // MOVEABLE | DISCARDABLE
const MEM_VERSION: u16 = 0x0030; // MOVEABLE | PURE

const VS_FFI_SIGNATURE: u32 = 0xFEEF_04BD;
const VS_FFI_STRUCVERSION: u32 = 0x0001_0000;
const VS_FFI_FILEFLAGSMASK: u32 = 0x0000_003F;
const VOS_NT_WINDOWS32: u32 = 0x0004_0004;
const VFT_APP: u32 = 0x0000_0001;

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

pub struct IconImage<'a> {
    pub width: u16,
    pub height: u16,
    pub png: &'a [u8],
}

pub struct VersionInfo<'a> {
    pub version: [u16; 4],
    pub product_name: &'a str,
    pub file_description: &'a str,
    pub original_filename: &'a str,
    pub internal_name: &'a str,
}

/// Parses `major.minor.patch` (ignoring any `-prerelease` or `+build` suffix) into a 4-part
/// Win32 version `[major, minor, patch, 0]`.
pub fn parse_version(version: &str) -> Result<[u16; 4], String> {
    let core = match version.find(['-', '+']) {
        Some(idx) if idx + 1 < version.len() => &version[..idx],
        Some(_) => return Err(format!("invalid version {version:?}: empty suffix")),
        None => version,
    };

    let mut parts = core.split('.');
    let mut parse_part = |label: &str| -> Result<u16, String> {
        let part = parts
            .next()
            .ok_or_else(|| format!("invalid version {version:?}: missing {label}"))?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("invalid version {version:?}: bad {label} {part:?}"));
        }
        part.parse::<u16>()
            .map_err(|_| format!("invalid version {version:?}: {label} out of u16 range"))
    };

    let major = parse_part("major")?;
    let minor = parse_part("minor")?;
    let patch = parse_part("patch")?;
    if parts.next().is_some() {
        return Err(format!(
            "invalid version {version:?}: expected 3 numeric parts"
        ));
    }

    Ok([major, minor, patch, 0])
}

/// Validates the PNG signature and IHDR chunk, returning `(width, height)`.
pub fn png_dimensions(png: &[u8]) -> Result<(u32, u32), String> {
    if png.len() < 24 || &png[..8] != PNG_SIGNATURE {
        return Err("missing PNG signature".to_string());
    }
    let ihdr_len = u32::from_be_bytes(png[8..12].try_into().unwrap());
    if ihdr_len != 13 || &png[12..16] != b"IHDR" {
        return Err("first PNG chunk is not a 13-byte IHDR".to_string());
    }
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    Ok((width, height))
}

pub fn build(icons: &[IconImage<'_>], info: &VersionInfo<'_>) -> Vec<u8> {
    assert!(!icons.is_empty(), "at least one icon image is required");
    assert!(
        icons.len() <= u16::MAX as usize,
        "too many icon images: {}",
        icons.len()
    );

    let mut out = Vec::new();
    // 32-bit `.res` files start with a 32-byte empty resource header so `cvtres`/`link.exe`
    // recognizes the 32-bit format instead of 16-bit Windows 3.1 resources.
    write_resource(&mut out, 0, 0, 0, 0, &[]);

    for (i, icon) in icons.iter().enumerate() {
        let id = u16::try_from(i + 1).expect("icon ID fits in u16");
        write_resource(&mut out, RT_ICON, id, MEM_ICON, LANG_EN_US, icon.png);
    }

    let group_icon = build_group_icon(icons);
    write_resource(
        &mut out,
        RT_GROUP_ICON,
        1,
        MEM_ICON,
        LANG_EN_US,
        &group_icon,
    );

    let version = build_version_info(info);
    write_resource(&mut out, RT_VERSION, 1, MEM_VERSION, LANG_EN_US, &version);

    out
}

fn write_resource(
    out: &mut Vec<u8>,
    type_id: u16,
    name_id: u16,
    memory_flags: u16,
    language_id: u16,
    data: &[u8],
) {
    pad4(out);
    let header_start = out.len();
    let data_size = u32::try_from(data.len()).expect("resource data fits in u32");

    push_u32(out, data_size);
    let header_size_pos = out.len();
    push_u32(out, 0);

    // Ordinal identifiers use a 0xFFFF prefix followed by the 16-bit ID.
    push_u16(out, 0xFFFF);
    push_u16(out, type_id);
    push_u16(out, 0xFFFF);
    push_u16(out, name_id);
    pad4(out);

    push_u32(out, 0); // DataVersion
    push_u16(out, memory_flags);
    push_u16(out, language_id);
    push_u32(out, 0); // Version
    push_u32(out, 0); // Characteristics

    let header_size = u32::try_from(out.len() - header_start).expect("header size fits in u32");
    out[header_size_pos..header_size_pos + 4].copy_from_slice(&header_size.to_le_bytes());

    out.extend_from_slice(data);
    pad4(out);
}

fn build_group_icon(icons: &[IconImage<'_>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + icons.len() * 14);
    push_u16(&mut out, 0); // idReserved
    push_u16(&mut out, 1); // idType = RES_ICON
    push_u16(
        &mut out,
        u16::try_from(icons.len()).expect("icon count fits in u16"),
    );

    for (i, icon) in icons.iter().enumerate() {
        out.push(encode_icon_dim(icon.width));
        out.push(encode_icon_dim(icon.height));
        out.push(0); // bColorCount (0 when >= 8 bpp)
        out.push(0); // bReserved
        push_u16(&mut out, 1); // wPlanes
        push_u16(&mut out, 32); // wBitCount (32-bit RGBA PNG)
        push_u32(
            &mut out,
            u32::try_from(icon.png.len()).expect("icon PNG size fits in u32"),
        );
        push_u16(&mut out, u16::try_from(i + 1).expect("icon ID fits in u16"));
    }

    out
}

fn encode_icon_dim(dim: u16) -> u8 {
    assert!(
        (1..=256).contains(&dim),
        "icon dimension {dim} must be in 1..=256"
    );
    // In GRPICONDIRENTRY / ICONRESDIR, a byte value of 0 encodes 256 pixels.
    if dim == 256 { 0 } else { dim as u8 }
}

fn build_version_info(info: &VersionInfo<'_>) -> Vec<u8> {
    let [major, minor, patch, build] = info.version;
    let version_str = format!("{major}.{minor}.{patch}.{build}");
    let ver_ms = (u32::from(major) << 16) | u32::from(minor);
    let ver_ls = (u32::from(patch) << 16) | u32::from(build);

    let mut out = Vec::new();
    let root_start = begin_version_node(&mut out, 52, 0, "VS_VERSION_INFO");

    // VS_FIXEDFILEINFO (13 DWORDs = 52 bytes)
    push_u32(&mut out, VS_FFI_SIGNATURE);
    push_u32(&mut out, VS_FFI_STRUCVERSION);
    push_u32(&mut out, ver_ms); // dwFileVersionMS
    push_u32(&mut out, ver_ls); // dwFileVersionLS
    push_u32(&mut out, ver_ms); // dwProductVersionMS
    push_u32(&mut out, ver_ls); // dwProductVersionLS
    push_u32(&mut out, VS_FFI_FILEFLAGSMASK);
    push_u32(&mut out, 0); // dwFileFlags
    push_u32(&mut out, VOS_NT_WINDOWS32);
    push_u32(&mut out, VFT_APP);
    push_u32(&mut out, 0); // dwFileSubtype
    push_u32(&mut out, 0); // dwFileDateMS
    push_u32(&mut out, 0); // dwFileDateLS

    let sfi_start = begin_version_node(&mut out, 0, 1, "StringFileInfo");
    let table_start = begin_version_node(&mut out, 0, 1, "040904B0");

    let strings = [
        ("CompanyName", "Efe Koca"),
        ("FileDescription", info.file_description),
        ("FileVersion", version_str.as_str()),
        ("InternalName", info.internal_name),
        ("LegalCopyright", "Copyright © 2026 Efe Koca"),
        ("OriginalFilename", info.original_filename),
        ("ProductName", info.product_name),
        ("ProductVersion", version_str.as_str()),
    ];
    for (key, value) in strings {
        write_version_string(&mut out, key, value);
    }

    finish_version_node(&mut out, table_start);
    finish_version_node(&mut out, sfi_start);

    let vfi_start = begin_version_node(&mut out, 0, 1, "VarFileInfo");
    let var_start = begin_version_node(&mut out, 4, 0, "Translation");
    // Low word is the language ID, high word is the code page.
    push_u16(&mut out, LANG_EN_US);
    push_u16(&mut out, CODEPAGE_UNICODE);
    finish_version_node(&mut out, var_start);
    finish_version_node(&mut out, vfi_start);

    finish_version_node(&mut out, root_start);
    out
}

fn begin_version_node(out: &mut Vec<u8>, value_len: u16, data_type: u16, key: &str) -> usize {
    pad4(out);
    let start = out.len();
    push_u16(out, 0); // wLength, patched by finish_version_node
    push_u16(out, value_len);
    push_u16(out, data_type);
    push_utf16_nul(out, key);
    pad4(out);
    start
}

fn finish_version_node(out: &mut [u8], start: usize) {
    let len = u16::try_from(out.len() - start).expect("version node fits in u16");
    out[start..start + 2].copy_from_slice(&len.to_le_bytes());
}

fn write_version_string(out: &mut Vec<u8>, key: &str, value: &str) {
    // For text nodes, wValueLength counts UTF-16 code units including the NUL terminator.
    let value_words =
        u16::try_from(value.encode_utf16().count() + 1).expect("version string length fits in u16");
    let start = begin_version_node(out, value_words, 1, key);
    push_utf16_nul(out, value);
    finish_version_node(out, start);
}

fn push_utf16_nul(out: &mut Vec<u8>, s: &str) {
    for unit in s.encode_utf16() {
        push_u16(out, unit);
    }
    push_u16(out, 0);
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn pad4(out: &mut Vec<u8>) {
    let rem = out.len() % 4;
    if rem != 0 {
        out.resize(out.len() + (4 - rem), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn read_u16(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
    }

    fn read_u32(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    fn align4(n: usize) -> usize {
        (n + 3) & !3
    }

    struct ParsedResource<'a> {
        offset: usize,
        header_size: usize,
        data_size: usize,
        type_id: u16,
        name_id: u16,
        memory_flags: u16,
        language_id: u16,
        data: &'a [u8],
    }

    fn parse_res_entries(res: &[u8]) -> Vec<ParsedResource<'_>> {
        let mut entries = Vec::new();
        let mut offset = 0;
        while offset < res.len() {
            assert_eq!(offset % 4, 0, "resource at {offset} is not DWORD-aligned");
            let data_size = read_u32(res, offset) as usize;
            let header_size = read_u32(res, offset + 4) as usize;
            assert_eq!(header_size, 32, "expected 32-byte ordinal RESOURCEHEADER");
            assert_eq!(read_u16(res, offset + 8), 0xFFFF);
            let type_id = read_u16(res, offset + 10);
            assert_eq!(read_u16(res, offset + 12), 0xFFFF);
            let name_id = read_u16(res, offset + 14);
            assert_eq!(read_u32(res, offset + 16), 0); // DataVersion
            let memory_flags = read_u16(res, offset + 20);
            let language_id = read_u16(res, offset + 22);
            assert_eq!(read_u32(res, offset + 24), 0); // Version
            assert_eq!(read_u32(res, offset + 28), 0); // Characteristics

            let data_start = offset + header_size;
            let data_end = data_start + data_size;
            let padded_end = align4(data_end);
            assert!(
                padded_end <= res.len(),
                "resource at {offset} extends past end of buffer"
            );
            assert!(
                res[data_end..padded_end].iter().all(|&b| b == 0),
                "non-zero padding after resource at {offset}"
            );

            entries.push(ParsedResource {
                offset,
                header_size,
                data_size,
                type_id,
                name_id,
                memory_flags,
                language_id,
                data: &res[data_start..data_end],
            });
            offset = padded_end;
        }
        entries
    }

    struct VersionNode<'a> {
        key: String,
        value_len: u16,
        data_type: u16,
        value: &'a [u8],
        children: Vec<VersionNode<'a>>,
    }

    fn parse_version_node(buf: &[u8], offset: usize) -> (VersionNode<'_>, usize) {
        assert_eq!(
            offset % 4,
            0,
            "version node at {offset} is not DWORD-aligned"
        );
        let total_len = read_u16(buf, offset) as usize;
        assert!(total_len >= 6, "version node header truncated");
        let value_len = read_u16(buf, offset + 2);
        let data_type = read_u16(buf, offset + 4);
        let end = offset + total_len;
        assert!(end <= buf.len(), "version node extends past end");

        let mut pos = offset + 6;
        let mut key_units = Vec::new();
        loop {
            let unit = read_u16(buf, pos);
            pos += 2;
            if unit == 0 {
                break;
            }
            key_units.push(unit);
        }
        let key = String::from_utf16(&key_units).expect("valid UTF-16 key");

        let value_start = align4(pos);
        assert!(buf[pos..value_start].iter().all(|&b| b == 0));
        let value_bytes = if data_type == 1 {
            usize::from(value_len) * 2
        } else {
            usize::from(value_len)
        };
        let value_end = value_start + value_bytes;
        assert!(value_end <= end, "value of {key:?} extends past wLength");
        let value = &buf[value_start..value_end];

        let mut children = Vec::new();
        let mut child_pos = align4(value_end);
        if child_pos < end {
            assert!(buf[value_end..child_pos].iter().all(|&b| b == 0));
        }
        let mut last_end = value_end;
        while child_pos < end {
            let (child, child_end) = parse_version_node(buf, child_pos);
            children.push(child);
            last_end = child_end;
            let next_pos = align4(child_end);
            if next_pos < end {
                assert!(buf[child_end..next_pos].iter().all(|&b| b == 0));
            }
            child_pos = next_pos;
        }
        assert_eq!(last_end, end, "trailing bytes in version node {key:?}");

        (
            VersionNode {
                key,
                value_len,
                data_type,
                value,
                children,
            },
            end,
        )
    }

    fn decode_utf16_nul(bytes: &[u8]) -> String {
        assert_eq!(bytes.len() % 2, 0);
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(
            units.last(),
            Some(&0),
            "UTF-16 string missing NUL terminator"
        );
        String::from_utf16(&units[..units.len() - 1]).expect("valid UTF-16 value")
    }

    fn sample_info(version: [u16; 4]) -> VersionInfo<'static> {
        VersionInfo {
            version,
            product_name: "Mistle",
            file_description: "Mistle",
            original_filename: "Mistle.exe",
            internal_name: "Mistle",
        }
    }

    #[test]
    fn parse_version_handles_semver_and_rejects_garbage() {
        assert_eq!(parse_version("0.0.0"), Ok([0, 0, 0, 0]));
        assert_eq!(parse_version("1.2.3"), Ok([1, 2, 3, 0]));
        assert_eq!(parse_version("1.2.3-beta.1"), Ok([1, 2, 3, 0]));
        assert_eq!(parse_version("1.2.3+build.7"), Ok([1, 2, 3, 0]));
        assert_eq!(parse_version("1.2.3-rc.1+sha"), Ok([1, 2, 3, 0]));
        assert_eq!(parse_version("65535.0.1"), Ok([65535, 0, 1, 0]));

        for bad in [
            "",
            "garbage",
            "1.2",
            "1.2.3.4",
            "1.2.a",
            "-1.0.0",
            "+1.0.0",
            "65536.0.0",
            "1.2.3-",
            "1..3",
        ] {
            assert!(parse_version(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn res_starts_with_32_byte_empty_resource_header() {
        let icons = [IconImage {
            width: 16,
            height: 16,
            png: b"fake16",
        }];
        let bytes = build(&icons, &sample_info([0, 0, 0, 0]));

        #[rustfmt::skip]
        let expected_empty_header: [u8; 32] = [
            0x00, 0x00, 0x00, 0x00, // DataSize = 0
            0x20, 0x00, 0x00, 0x00, // HeaderSize = 32
            0xFF, 0xFF, 0x00, 0x00, // TYPE = ordinal 0
            0xFF, 0xFF, 0x00, 0x00, // NAME = ordinal 0
            0x00, 0x00, 0x00, 0x00, // DataVersion = 0
            0x00, 0x00,             // MemoryFlags = 0
            0x00, 0x00,             // LanguageId = 0
            0x00, 0x00, 0x00, 0x00, // Version = 0
            0x00, 0x00, 0x00, 0x00, // Characteristics = 0
        ];
        assert_eq!(&bytes[..32], &expected_empty_header);
    }

    #[test]
    fn resources_are_dword_aligned_and_match_total_length() {
        // Fake payloads with lengths covering every remainder mod 4 (1, 2, 3, 0, 1).
        let icons = [
            IconImage {
                width: 16,
                height: 16,
                png: b"12345",
            },
            IconImage {
                width: 24,
                height: 24,
                png: b"123456",
            },
            IconImage {
                width: 32,
                height: 32,
                png: b"1234567",
            },
            IconImage {
                width: 48,
                height: 48,
                png: b"12345678",
            },
            IconImage {
                width: 256,
                height: 256,
                png: b"123456789",
            },
        ];
        let bytes = build(&icons, &sample_info([0, 0, 0, 0]));
        assert_eq!(bytes.len() % 4, 0);

        let entries = parse_res_entries(&bytes);
        let types_and_ids: Vec<(u16, u16)> =
            entries.iter().map(|e| (e.type_id, e.name_id)).collect();
        assert_eq!(
            types_and_ids,
            vec![
                (0, 0),
                (RT_ICON, 1),
                (RT_ICON, 2),
                (RT_ICON, 3),
                (RT_ICON, 4),
                (RT_ICON, 5),
                (RT_GROUP_ICON, 1),
                (RT_VERSION, 1),
            ]
        );

        let summed_len: usize = entries
            .iter()
            .map(|e| e.header_size + align4(e.data_size))
            .sum();
        assert_eq!(summed_len, bytes.len());
        assert!(
            entries
                .iter()
                .all(|e| e.offset % 4 == 0 && e.header_size % 4 == 0)
        );
    }

    #[test]
    fn group_icon_lists_every_image_with_expected_ids_sizes_and_256_rule() {
        let payloads: [&[u8]; 5] = [b"p16", b"p24__", b"p32____", b"p48_____", b"p256______"];
        let sizes = [16u16, 24, 32, 48, 256];
        let icons: Vec<IconImage<'_>> = sizes
            .iter()
            .zip(payloads.iter())
            .map(|(&s, &png)| IconImage {
                width: s,
                height: s,
                png,
            })
            .collect();

        let bytes = build(&icons, &sample_info([1, 2, 3, 0]));
        let entries = parse_res_entries(&bytes);

        let icon_entries: Vec<&ParsedResource<'_>> =
            entries.iter().filter(|e| e.type_id == RT_ICON).collect();
        assert_eq!(icon_entries.len(), 5);
        for (i, (entry, &expected_png)) in icon_entries.iter().zip(payloads.iter()).enumerate() {
            assert_eq!(entry.name_id, (i + 1) as u16);
            assert_eq!(entry.memory_flags, MEM_ICON);
            assert_eq!(entry.language_id, LANG_EN_US);
            assert_eq!(entry.data, expected_png);
        }

        let group = entries
            .iter()
            .find(|e| e.type_id == RT_GROUP_ICON && e.name_id == 1)
            .expect("RT_GROUP_ICON ID 1");
        assert_eq!(group.memory_flags, MEM_ICON);
        assert_eq!(group.language_id, LANG_EN_US);
        assert_eq!(group.data.len(), 6 + 5 * 14);
        assert_eq!(read_u16(group.data, 0), 0); // idReserved
        assert_eq!(read_u16(group.data, 2), 1); // idType = RES_ICON
        assert_eq!(read_u16(group.data, 4), 5); // idCount

        let expected_dims = [16u8, 24, 32, 48, 0]; // 256 encodes as 0
        for i in 0..5 {
            let base = 6 + i * 14;
            assert_eq!(group.data[base], expected_dims[i]); // bWidth
            assert_eq!(group.data[base + 1], expected_dims[i]); // bHeight
            assert_eq!(group.data[base + 2], 0); // bColorCount
            assert_eq!(group.data[base + 3], 0); // bReserved
            assert_eq!(read_u16(group.data, base + 4), 1); // wPlanes
            assert_eq!(read_u16(group.data, base + 6), 32); // wBitCount
            assert_eq!(read_u32(group.data, base + 8) as usize, payloads[i].len());
            assert_eq!(read_u16(group.data, base + 12), (i + 1) as u16); // nId
        }
    }

    #[test]
    fn version_info_round_trips_fixed_info_strings_and_translation() {
        let icons = [IconImage {
            width: 16,
            height: 16,
            png: b"fake",
        }];
        // Exercise both even and odd UTF-16 length version strings so inter-block padding runs.
        for (version, expected_str) in [([1, 2, 3, 0], "1.2.3.0"), ([1, 2, 10, 0], "1.2.10.0")] {
            let bytes = build(&icons, &sample_info(version));
            let entries = parse_res_entries(&bytes);
            let ver_entry = entries
                .iter()
                .find(|e| e.type_id == RT_VERSION && e.name_id == 1)
                .expect("RT_VERSION ID 1");
            assert_eq!(ver_entry.memory_flags, MEM_VERSION);
            assert_eq!(ver_entry.language_id, LANG_EN_US);

            let (root, root_end) = parse_version_node(ver_entry.data, 0);
            assert_eq!(root_end, ver_entry.data.len());
            assert_eq!(root.key, "VS_VERSION_INFO");
            assert_eq!(root.data_type, 0);
            assert_eq!(root.value_len, 52);
            assert_eq!(root.value.len(), 52);

            let expected_ms = (u32::from(version[0]) << 16) | u32::from(version[1]);
            let expected_ls = (u32::from(version[2]) << 16) | u32::from(version[3]);
            assert_eq!(read_u32(root.value, 0), 0xFEEF_04BD);
            assert_eq!(read_u32(root.value, 4), 0x0001_0000);
            assert_eq!(read_u32(root.value, 8), expected_ms);
            assert_eq!(read_u32(root.value, 12), expected_ls);
            assert_eq!(read_u32(root.value, 16), expected_ms);
            assert_eq!(read_u32(root.value, 20), expected_ls);
            assert_eq!(read_u32(root.value, 24), 0x0000_003F);
            assert_eq!(read_u32(root.value, 28), 0);
            assert_eq!(read_u32(root.value, 32), 0x0004_0004);
            assert_eq!(read_u32(root.value, 36), 0x0000_0001);
            assert_eq!(read_u32(root.value, 40), 0);
            assert_eq!(read_u32(root.value, 44), 0);
            assert_eq!(read_u32(root.value, 48), 0);

            assert_eq!(root.children.len(), 2);

            let sfi = &root.children[0];
            assert_eq!(sfi.key, "StringFileInfo");
            assert_eq!(sfi.data_type, 1);
            assert_eq!(sfi.value_len, 0);
            assert_eq!(sfi.children.len(), 1);

            let table = &sfi.children[0];
            assert_eq!(table.key, "040904B0");
            assert_eq!(table.data_type, 1);
            assert_eq!(table.value_len, 0);

            let pairs: Vec<(&str, String)> = table
                .children
                .iter()
                .map(|node| {
                    assert_eq!(node.data_type, 1);
                    let decoded = decode_utf16_nul(node.value);
                    assert_eq!(node.value_len as usize, decoded.encode_utf16().count() + 1);
                    assert!(node.children.is_empty());
                    (node.key.as_str(), decoded)
                })
                .collect();
            assert_eq!(
                pairs,
                vec![
                    ("CompanyName", "Efe Koca".to_string()),
                    ("FileDescription", "Mistle".to_string()),
                    ("FileVersion", expected_str.to_string()),
                    ("InternalName", "Mistle".to_string()),
                    ("LegalCopyright", "Copyright © 2026 Efe Koca".to_string()),
                    ("OriginalFilename", "Mistle.exe".to_string()),
                    ("ProductName", "Mistle".to_string()),
                    ("ProductVersion", expected_str.to_string()),
                ]
            );

            let vfi = &root.children[1];
            assert_eq!(vfi.key, "VarFileInfo");
            assert_eq!(vfi.data_type, 1);
            assert_eq!(vfi.value_len, 0);
            assert_eq!(vfi.children.len(), 1);

            let trans = &vfi.children[0];
            assert_eq!(trans.key, "Translation");
            assert_eq!(trans.data_type, 0);
            assert_eq!(trans.value_len, 4);
            assert_eq!(trans.value.len(), 4);
            assert_eq!(read_u16(trans.value, 0), 0x0409);
            assert_eq!(read_u16(trans.value, 2), 0x04B0);
        }
    }

    #[test]
    fn real_icon_pngs_match_declared_sizes() {
        assert!(png_dimensions(b"not a png").is_err());

        let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("repo root")
            .join("packaging")
            .join("windows")
            .join("Assets");

        for size in [16u32, 24, 32, 48, 256] {
            let path = assets_dir.join(format!("Square44x44Logo.targetsize-{size}.png"));
            let data = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
            assert_eq!(
                png_dimensions(&data),
                Ok((size, size)),
                "unexpected IHDR size for {}",
                path.display()
            );
        }
    }
}
