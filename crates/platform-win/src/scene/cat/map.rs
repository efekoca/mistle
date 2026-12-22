//! Kiri's frames stay in the file. Windows can drop these clean pages whenever it needs memory,
//! and they don't count as ours.
use std::{fs::File, ops::Deref, os::windows::io::AsRawHandle};

use effects_render::cat::Bytes;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY,
    UnmapViewOfFile,
};

struct Map(MEMORY_MAPPED_VIEW_ADDRESS, usize);

// SAFETY: the view is read-only, so no thread can write through it.
unsafe impl Send for Map {}

impl Deref for Map {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: the view covers `self.1` bytes and stays mapped until `self` drops.
        unsafe { std::slice::from_raw_parts(self.0.Value.cast(), self.1) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `MapViewOfFile` and is unmapped once.
        let _ = unsafe { UnmapViewOfFile(self.0) };
    }
}

pub(super) fn map(file: File, len: usize) -> Option<Bytes> {
    // SAFETY: `file` is open here. The view keeps the section alive after both handles close.
    unsafe {
        let section = CreateFileMappingW(
            HANDLE(file.as_raw_handle()),
            None,
            PAGE_READONLY,
            0,
            0,
            None,
        )
        .ok()?;
        let view = MapViewOfFile(section, FILE_MAP_READ, 0, 0, len);
        let _ = CloseHandle(section);
        (!view.Value.is_null()).then(|| Box::new(Map(view, len)) as Bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_outlives_its_handles_and_reads_the_same_bytes() {
        let path = std::env::temp_dir().join(format!("mistle-map-{}", std::process::id()));
        let bytes: Vec<u8> = (0..40_000u32).map(|i| (i * 7) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let view = map(File::open(&path).unwrap(), bytes.len()).unwrap();
        assert_eq!(**view, bytes[..]);
        drop(view);
        std::fs::write(&path, []).unwrap();
        assert!(map(File::open(&path).unwrap(), 0).is_none());
        std::fs::remove_file(&path).unwrap();
    }
}
