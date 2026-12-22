//! Kiri's frames stay in the file. The system can drop these clean pages whenever it needs
//! memory, and they don't count as ours.
use effects_render::cat::Bytes;
use std::{fs::File, ops::Deref, os::fd::AsRawFd, ptr::null_mut};

struct Map(*mut libc::c_void, usize);

// Read-only and private: no thread can write through it.
unsafe impl Send for Map {}

impl Deref for Map {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.0.cast(), self.1) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.0, self.1) };
    }
}

pub(super) fn map(file: File, len: usize) -> Option<Bytes> {
    let fd = file.as_raw_fd();
    let at = unsafe { libc::mmap(null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, fd, 0) };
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
