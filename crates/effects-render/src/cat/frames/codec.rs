//! MCAT3D16 pixel streams, produced by desktop-codec.mjs.
use super::{Capture, WIDTH, WITH_FOREGROUND, take, uint};

// Reference byte, four lengths, four padded lanes, Adler-32.
pub(super) const MIN_STREAM: usize = 1 + 4 * 4 + 4 * 3 + 4;

pub(super) struct Decoder {
    scratch: Vec<u8>,
    base: Vec<u8>,
    cached: Option<usize>,
}

fn has_dependent(poses: &[Capture], index: usize) -> bool {
    let start = index.saturating_sub(2);
    let end = index.saturating_add(3).min(poses.len());
    poses[start..end]
        .iter()
        .enumerate()
        .any(|(offset, pose)| start + offset != index && pose.reference == index)
}

impl Decoder {
    pub(super) fn new() -> Self {
        Self {
            scratch: Vec::new(),
            base: Vec::with_capacity(WITH_FOREGROUND),
            cached: None,
        }
    }

    pub(super) fn decode(
        &mut self,
        bytes: &[u8],
        poses: &[Capture],
        index: usize,
        pixels: &mut [u8],
    ) -> Option<()> {
        let reference = poses[index].reference;
        let stream = |i: usize| &bytes[poses[i].stream.clone()];
        if self.cached != Some(reference) || self.base.len() != pixels.len() {
            if reference == index && !has_dependent(poses, index) {
                pixels.fill(0);
                return unpack(stream(index), &mut self.scratch, pixels, false);
            }
            // Never expose a half-decoded reference or let the raised
            // shadow edit contaminate a later frame on the ground.
            self.cached = None;
            self.base.clear();
            self.base.resize(pixels.len(), 0);
            unpack(stream(reference), &mut self.scratch, &mut self.base, false)?;
            self.cached = Some(reference);
        }
        pixels.copy_from_slice(&self.base);
        if reference != index {
            unpack(stream(index), &mut self.scratch, pixels, true)?;
        }
        Some(())
    }
}

// Fixed canonical Huffman code. Signed residuals are zigzag coded,
// symbols 256..318 represent runs of 2..64 zeroes. Unused codes fail.
#[derive(Clone, Copy)]
struct Symbol {
    byte: u8,
    count: u8,
    bits: u8,
}

static TABLE: [Symbol; 2048] = {
    // (first, last, width) in the same order as desktop-codec.mjs.
    let ranges = [
        (1, 2, 3),
        (0, 0, 4),
        (3, 4, 4),
        (5, 6, 5),
        (256, 257, 5),
        (7, 12, 6),
        (13, 20, 7),
        (21, 38, 8),
        (258, 261, 8),
        (39, 60, 9),
        (61, 100, 10),
        (262, 269, 10),
        (101, 255, 11),
        (270, 318, 11),
    ];
    let mut table = [Symbol {
        byte: 0,
        count: 0,
        bits: 0,
    }; 2048];
    let mut code = 0usize;
    let mut i = 0;
    while i < ranges.len() {
        let (mut value, end, bits) = ranges[i];
        while value <= end {
            let (byte, count) = if value < 256 {
                (((value >> 1) ^ -(value & 1)) as u8, 1)
            } else {
                (0, (value - 254) as u8)
            };
            let limit = code + (1 << (11 - bits));
            while code < limit {
                table[code.reverse_bits() >> (usize::BITS - 11)] = Symbol { byte, count, bits };
                code += 1;
            }
            value += 1;
        }
        i += 1;
    }
    table
};

struct Lane<'a> {
    bytes: &'a [u8],
    bit: usize,
}

impl Lane<'_> {
    #[inline]
    fn read(&mut self) -> Option<Symbol> {
        let word = u32::from_le_bytes(*self.bytes.get(self.bit / 8..)?.first_chunk()?);
        let symbol = TABLE[((word >> (self.bit % 8)) & 2047) as usize];
        self.bit += usize::from(symbol.bits);
        (symbol.bits != 0).then_some(symbol)
    }
}

fn expand<'a>(stream: &[u8], scratch: &'a mut Vec<u8>, limit: usize) -> Option<&'a [u8]> {
    let (body, check) = stream.split_last_chunk::<4>()?;
    if miniz_oxide::mz_adler32_oxide(1, body) != u32::from_le_bytes(*check) {
        return None;
    }
    let mut input = body.get(1..)?; // The index already consumed the reference.
    let len = uint(&mut input)?;
    if len > limit {
        return None;
    }
    let sizes = [uint(&mut input)?, uint(&mut input)?, uint(&mut input)?];
    let mut lanes = [
        take(&mut input, sizes[0])?,
        take(&mut input, sizes[1])?,
        take(&mut input, sizes[2])?,
        input,
    ]
    .map(|bytes| Lane { bytes, bit: 0 });
    scratch.clear();
    scratch.resize(len, 0);
    let mut pos = 0;
    // The four lookups don't depend on one another's bit positions.
    // Reserve room for four maximal runs, then decode the tail singly.
    while pos + 4 * 64 <= len {
        let [a, b, c, d] = &mut lanes;
        for s in [a.read()?, b.read()?, c.read()?, d.read()?] {
            scratch[pos] = s.byte;
            pos += usize::from(s.count);
        }
    }
    let mut lane = 0;
    while pos < len {
        let s = lanes[lane].read()?;
        scratch[pos] = s.byte;
        pos += usize::from(s.count);
        lane = (lane + 1) % 4;
    }
    // Three bytes of lookahead after the last code permit a 32-bit read.
    if pos != len || lanes.iter().any(|l| l.bit.div_ceil(8) + 3 != l.bytes.len()) {
        return None;
    }
    Some(scratch)
}

fn unpack(stream: &[u8], scratch: &mut Vec<u8>, pixels: &mut [u8], delta: bool) -> Option<()> {
    let rows = pixels.len() / (WIDTH * 4);
    let raw = expand(stream, scratch, pixels.len() + rows * 2)?;
    // Each row stores (left, count). The four residual channels follow
    // the complete row table in B-G, G, R-G, A order, without padding.
    let (spans, channels) = raw.split_at_checked(rows * 2)?;
    let n = channels.len() / 4;
    if channels.len() != n * 4 {
        return None;
    }
    let (blue, channels) = channels.split_at(n);
    let (green, channels) = channels.split_at(n);
    let (red, alpha) = channels.split_at(n);
    let mut at = 0;
    let rows = pixels.chunks_exact_mut(WIDTH * 4);
    for (row, span) in rows.zip(spans.chunks_exact(2)) {
        let left = usize::from(span[0]);
        let count = usize::from(span[1]);
        let dst = row.get_mut(left * 4..(left + count) * 4)?;
        if at + count > n {
            return None;
        }
        let mut prev = [0u8; 4];
        for (i, texel) in (at..at + count).zip(dst.chunks_exact_mut(4)) {
            let pixel = texel.first_chunk_mut::<4>()?;
            let [b, g, r, a] = if delta { *pixel } else { prev };
            let dg = green[i];
            *pixel = [
                b.wrapping_add(blue[i]).wrapping_add(dg),
                g.wrapping_add(dg),
                r.wrapping_add(red[i]).wrapping_add(dg),
                a.wrapping_add(alpha[i]),
            ];
            prev = *pixel;
        }
        at += count;
    }
    (at == n).then_some(())
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::cat) fn fixture_stream(reference: u8, raw: &[u8]) -> Vec<u8> {
    // Use just literals so decoder tests can also express invalid row tables.
    let mut lanes: [Vec<u8>; 4] = std::array::from_fn(|_| Vec::new());
    let mut bits = [0; 4];
    for (i, &byte) in raw.iter().enumerate() {
        let lane = i % 4;
        let code = TABLE
            .iter()
            .position(|s| s.byte == byte && s.count == 1)
            .unwrap();
        for shift in 0..TABLE[code].bits {
            let bit = bits[lane];
            if bit % 8 == 0 {
                lanes[lane].push(0);
            }
            lanes[lane][bit / 8] |= (((code >> shift) & 1) as u8) << (bit % 8);
            bits[lane] += 1;
        }
    }
    let mut stream = vec![reference];
    stream.extend((raw.len() as u32).to_le_bytes());
    for lane in &lanes[..3] {
        stream.extend((lane.len() as u32 + 3).to_le_bytes());
    }
    for lane in lanes {
        stream.extend(lane);
        stream.extend([0; 3]);
    }
    stream.extend(miniz_oxide::mz_adler32_oxide(1, &stream).to_le_bytes());
    stream
}

#[test]
fn node_key_restores_wrapping_channels_and_sparse_snow() {
    // Generated by encodeGroup with the three texels below. Exercise
    // the wire format even on hosts without the optional captures.
    let stream = [
        0, 76, 2, 0, 0, 10, 0, 0, 0, 11, 0, 0, 0, 10, 0, 0, 0, 225, 207, 213, 63, 63, 207, 0, 0, 0,
        0, 7, 252, 153, 127, 150, 39, 45, 3, 0, 0, 0, 246, 231, 63, 127, 145, 173, 133, 0, 0, 0,
        127, 254, 252, 159, 43, 31, 234, 6, 0, 0, 0, 248, 15, 39, 125,
    ];
    let mut pixels = vec![0; super::BYTES];
    let mut expected = pixels.clone();
    let first = 4 * (WIDTH + 211);
    let snow = 4 * (WIDTH * super::HEIGHT + 7);
    expected[first..first + 8].copy_from_slice(&[250, 1, 153, 255, 12, 129, 15, 230]);
    expected[snow..snow + 4].copy_from_slice(&[2, 2, 14, 22]);
    unpack(&stream, &mut Vec::new(), &mut pixels, false).unwrap();
    assert!(pixels == expected);
}

#[test]
fn malformed_spans_cannot_cross_rows_or_read_stale_residuals() {
    let mut pixels = vec![0; WIDTH * 4];
    let mut scratch = vec![42; 64];
    for raw in [
        &[223, 2, 1, 1, 1, 1, 1, 1, 1, 1][..],
        &[0, 1, 1, 1, 1],
        &[0, 1],
        &[0, 0, 1, 1, 1, 1],
        &[0],
    ] {
        let stream = fixture_stream(0, raw);
        assert!(unpack(&stream, &mut scratch, &mut pixels, false).is_none());
    }
}

#[test]
fn shared_key_reuses_base_without_reunpack_extra_ram_or_contamination() {
    let pose = |reference, stream| Capture {
        phase: 0.,
        feet: [[0.; 2]; 4],
        weights: [0.25; 4],
        centers: [[0.; 2]; 3],
        fit: [1.; 3],
        shift: 0.,
        travel: 0.,
        socket: [0.; 2],
        reference,
        stream,
        crest: None,
    };
    let make_raw = |size: usize, row: usize, residual: [u8; 4]| {
        let mut raw = vec![0; size / (WIDTH * 2)];
        raw[row * 2 + 1] = 1;
        raw.extend(residual);
        raw
    };
    let mut bytes = Vec::new();
    let mut push = |reference: u8, raw: &[u8]| {
        let start = bytes.len();
        bytes.extend(fixture_stream(reference, raw));
        start..bytes.len()
    };
    // Key pixel: G=20, B-G=246 (-10 -> B=10), R-G=10 (-> R=30), A=255.
    let key2 = push(0, &make_raw(super::BYTES, 0, [246, 20, 10, 255]));
    let delta2 = push(0, &make_raw(super::BYTES, 0, [0, 1, 0, 255]));
    let solo2 = push(2, &make_raw(super::BYTES, 0, [0, 7, 0, 99]));
    let fg_row = super::HEIGHT * 2;
    let key3 = push(3, &make_raw(WITH_FOREGROUND, fg_row, [0, 50, 0, 200]));
    let delta3 = push(3, &make_raw(WITH_FOREGROUND, fg_row, [0, 2, 0, 1]));
    let poses = [
        pose(0, key2.clone()),
        pose(0, delta2),
        pose(2, solo2),
        pose(3, key3.clone()),
        pose(3, delta3),
    ];

    let mut dec = Decoder::new();
    let mut pixels = vec![0; super::BYTES];
    dec.decode(&bytes, &poses, 0, &mut pixels).unwrap();
    assert_eq!(dec.cached, Some(0));
    assert_eq!(dec.base.capacity(), WITH_FOREGROUND);
    assert_eq!(&pixels[..4], &[10, 20, 30, 255]);

    // Mutating pixels (as lift_shadow does) must not contaminate self.base.
    pixels[3] = 0;
    dec.decode(&bytes, &poses, 0, &mut pixels).unwrap();
    assert_eq!(&pixels[..4], &[10, 20, 30, 255]);

    // Corrupting the key stream proves the following delta uses self.base directly.
    let mut corrupt_key = bytes.clone();
    corrupt_key[key2.start + 19] ^= 1;
    dec.decode(&corrupt_key, &poses, 1, &mut pixels).unwrap();
    assert_eq!(&pixels[..4], &[11, 21, 31, 254]);

    // A standalone key unpacks directly into pixels without evicting self.base.
    dec.decode(&corrupt_key, &poses, 2, &mut pixels).unwrap();
    assert_eq!(&pixels[..4], &[7, 7, 7, 99]);
    assert_eq!(dec.cached, Some(0));

    // Switching to 3-layer frames and back keeps capacity fixed without panic.
    let mut fg_pixels = vec![0; WITH_FOREGROUND];
    let fg_at = fg_row * WIDTH * 4;
    dec.decode(&bytes, &poses, 3, &mut fg_pixels).unwrap();
    assert_eq!(dec.cached, Some(3));
    assert_eq!(dec.base.capacity(), WITH_FOREGROUND);
    assert_eq!(&fg_pixels[fg_at..fg_at + 4], &[50, 50, 50, 200]);
    dec.decode(&bytes, &poses, 4, &mut fg_pixels).unwrap();
    assert_eq!(&fg_pixels[fg_at..fg_at + 4], &[52, 52, 52, 201]);

    // A mismatched buffer size or failed key decode invalidates the cache safely.
    dec.decode(&bytes, &poses, 0, &mut pixels).unwrap();
    assert!(dec.decode(&bytes, &poses, 0, &mut fg_pixels).is_none());
    assert_eq!(dec.cached, None);
    let mut bad_key3 = bytes;
    bad_key3[key3.start + 19] ^= 1;
    assert!(dec.decode(&bad_key3, &poses, 3, &mut fg_pixels).is_none());
    assert_eq!(dec.cached, None);
    assert!(dec.decode(&bad_key3, &poses, 4, &mut fg_pixels).is_none());
    assert_eq!(dec.base.capacity(), WITH_FOREGROUND);
}
