//! Puts a new AppImage together from the one that is here and the parts that changed.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;

/// scripts/package-linux.sh cuts the images into these.
pub const BLOCK: u64 = 256 * 1024;
/// Parts closer together than this are asked for as one.
const NEAR: u64 = 4 * BLOCK;
/// With more to ask for, the whole image comes instead.
const MOST_PARTS: usize = 16;
const MOST_BYTES: u64 = 64 << 20;

type Digest = [u8; 32];

/// The digests of an image `size` bytes long, one on each line.
pub fn digests(text: &str, size: u64) -> Option<Vec<Digest>> {
    let digests: Option<Vec<Digest>> = text.lines().map(super::unhex).collect();
    digests.filter(|d| d.len() as u64 == size.div_ceil(BLOCK))
}

/// How long the list for an image of `size` bytes is.
pub fn longest_list(size: u64) -> u64 {
    size.div_ceil(BLOCK) * 65
}

/// Where in `old` each block of the new image is.
pub fn found(mut old: impl Read, blocks: &[Digest]) -> io::Result<Vec<Option<u64>>> {
    let mut here = HashMap::new();
    let mut block = Vec::with_capacity(BLOCK as usize);
    for at in (0..).step_by(BLOCK as usize) {
        block.clear();
        if old.by_ref().take(BLOCK).read_to_end(&mut block)? == 0 {
            break;
        }
        here.entry(hmac_sha256::Hash::hash(&block)).or_insert(at);
    }
    Ok(blocks.iter().map(|b| here.get(b).copied()).collect())
}

/// The bytes to ask for, or none when the whole image is less trouble.
pub fn missing(found: &[Option<u64>], size: u64) -> Option<Vec<Range<u64>>> {
    let mut parts: Vec<Range<u64>> = Vec::new();
    for (i, _) in found.iter().enumerate().filter(|(_, at)| at.is_none()) {
        let start = i as u64 * BLOCK;
        let end = (start + BLOCK).min(size);
        match parts.last_mut() {
            Some(last) if start - last.end < NEAR => last.end = end,
            _ => parts.push(start..end),
        }
    }
    let bytes: u64 = parts.iter().map(|p| p.end - p.start).sum();
    (parts.len() <= MOST_PARTS && bytes <= MOST_BYTES).then_some(parts)
}

/// Writes the new image: what `found` says from `old`, then the `parts` that `fetch` gives.
pub fn build(
    old: &mut File,
    new: &mut File,
    found: &[Option<u64>],
    parts: &[Range<u64>],
    mut fetch: impl FnMut(&Range<u64>) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    let mut put = |at: u64, bytes: &[u8]| -> io::Result<()> {
        new.seek(SeekFrom::Start(at))?;
        new.write_all(bytes)
    };
    let mut block = Vec::with_capacity(BLOCK as usize);
    for (i, at) in found.iter().enumerate() {
        let Some(at) = at else { continue };
        block.clear();
        old.seek(SeekFrom::Start(*at))
            .and_then(|_| old.take(BLOCK).read_to_end(&mut block))
            .and_then(|_| put(i as u64 * BLOCK, &block))
            .map_err(|e| e.to_string())?;
    }
    for part in parts {
        let bytes = fetch(part)?;
        if bytes.len() as u64 != part.end - part.start {
            return Err(format!("{} bytes came for {part:?}", bytes.len()));
        }
        put(part.start, &bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}
