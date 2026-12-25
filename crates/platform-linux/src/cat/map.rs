//! Kiri's frames stay in the file. The system can drop these clean pages whenever it needs
//! memory, and they don't count as ours.

use std::fs::File;
use std::ops::Deref;
use std::os::fd::AsRawFd;
use std::ptr::null_mut;

use effects_render::cat::Bytes;

struct Map(*mut libc::c_void, usize);

// SAFETY: read-only and private, so no thread can write through it.
unsafe impl Send for Map {}

impl Deref for Map {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: the mapping has this length and lives as long as `self`.
        unsafe { std::slice::from_raw_parts(self.0.cast(), self.1) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: made by `map` with this length, and no slice of it is left.
        unsafe { libc::munmap(self.0, self.1) };
    }
}

pub(super) fn map(file: File, len: usize) -> Option<Bytes> {
    let (fd, read) = (file.as_raw_fd(), libc::PROT_READ);
    // SAFETY: a new mapping, wherever the kernel puts it.
    let at = unsafe { libc::mmap(null_mut(), len, read, libc::MAP_PRIVATE, fd, 0) };
    (at != libc::MAP_FAILED).then(|| Box::new(Map(at, len)) as Bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_outlives_its_file_and_reads_the_same_bytes() {
        let path = std::env::temp_dir().join(format!("mistle-map-{}", std::process::id()));
        let bytes: Vec<u8> = (0..40_000u32).map(|i| (i * 7) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let map = map(File::open(&path).unwrap(), bytes.len()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(**map, bytes[..]);
        assert!(super::map(File::open("/dev/null").unwrap(), 0).is_none());
    }
}
