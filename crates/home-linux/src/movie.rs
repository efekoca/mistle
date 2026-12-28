//! An MP4 file around H.264 pictures that come already encoded. Its index goes ahead of them, so
//! that a player on the web can start before it has the whole file.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use home_win::video::{Destination, Mp4ExportParams, UnfinishedClip};
use serde::Deserialize;

/// How long a picture shows, in parts of a second of which there are `TICKS` times the frame rate.
const TICKS: u32 = 512;
/// The index apart from its lists, with room to spare.
const FIXED: usize = 2048;
/// MP4 counts its seconds from 1904.
const TO_1904: u64 = 2_082_844_800;

/// What the colours of the pictures mean, in the words of the web.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Colours {
    primaries: Option<String>,
    transfer: Option<String>,
    matrix: Option<String>,
    full_range: Option<bool>,
}

/// Leaves nothing behind unless it is finished.
pub struct Movie {
    params: Mp4ExportParams,
    target: Destination,
    // Closed before `part` goes, as a network folder may keep a file that is still open.
    file: BufWriter<File>,
    part: UnfinishedClip,
    /// What a decoder needs to know first, as H.264 packs it.
    format: Vec<u8>,
    colours: Colours,
    sizes: Vec<u32>,
    /// The pictures that need no other, counted from 1.
    keys: Vec<u32>,
}

impl Movie {
    pub fn create(target: Destination, job: u64, params: Mp4ExportParams) -> io::Result<Self> {
        let part = UnfinishedClip::beside(&target.path, job)?;
        let mut movie = Self {
            params,
            target,
            file: BufWriter::new(File::create(&part.file)?),
            part,
            format: Vec::new(),
            colours: Colours::default(),
            sizes: Vec::new(),
            keys: Vec::new(),
        };
        movie.file.write_all(&kind())?;
        let room = movie.room() - 8;
        movie.file.write_all(&atom(b"free", &[&vec![0; room]]))?;
        movie.file.write_all(&atom(b"mdat", &[]))?;
        Ok(movie)
    }

    /// Bytes kept for the index.
    fn room(&self) -> usize {
        FIXED + self.params.total_frames as usize * 8
    }

    pub fn describe(&mut self, format: Vec<u8>, colours: Colours) {
        self.format = format;
        self.colours = colours;
    }

    /// Adds the next picture.
    pub fn push(&mut self, picture: &[u8], key: bool) -> io::Result<()> {
        self.file.write_all(picture)?;
        self.sizes.push(picture.len() as u32);
        if key {
            self.keys.push(self.sizes.len() as u32);
        }
        Ok(())
    }

    /// Puts the file in its place and says where. Fails with `AlreadyExists` where that would
    /// replace a file nobody was asked about.
    pub fn finish(mut self) -> io::Result<PathBuf> {
        if self.sizes.len() != self.params.total_frames as usize || self.format.is_empty() {
            return Err(io::Error::other("the encoder left pictures out"));
        }
        let mut index = self.index();
        let rest = self.room().checked_sub(index.len() + 8);
        let rest = rest.ok_or_else(|| io::Error::other("the clip’s index is too long"))?;
        index.extend(atom(b"free", &[&vec![0; rest]]));
        let pictures: u64 = self.sizes.iter().map(|&size| u64::from(size)).sum();
        let pictures = u32::try_from(8 + pictures).map_err(io::Error::other)?;
        self.file.seek(SeekFrom::Start(kind().len() as u64))?;
        self.file.write_all(&index)?;
        self.file.write_all(&pictures.to_be_bytes())?;
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        let Self {
            file, part, target, ..
        } = self;
        drop(file);
        target.receive(&part.file)?;
        Ok(target.path)
    }

    fn index(&self) -> Vec<u8> {
        let Mp4ExportParams {
            width,
            height,
            fps,
            total_frames,
        } = self.params;
        let scale = (fps * TICKS).to_be_bytes();
        let length = (total_frames * TICKS).to_be_bytes();
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = ((now.unwrap_or_default().as_secs() + TO_1904) as u32).to_be_bytes();
        let matrix = words(&[0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000]);
        let size = words(&[width << 16, height << 16]);

        let about = full(
            b"mvhd",
            0,
            &[
                &now,
                &now,
                &scale,
                &length,
                &words(&[0x1_0000, 0x100_0000, 0, 0]),
                &matrix,
                &[0; 24],
                &words(&[2]),
            ],
        );
        let track = full(
            b"tkhd",
            3,
            &[
                &now,
                &now,
                &words(&[1, 0]),
                &length,
                &[0; 16],
                &matrix,
                &size,
            ],
        );
        // In no language.
        let media = full(
            b"mdhd",
            0,
            &[&now, &now, &scale, &length, &[0x55, 0xc4, 0, 0]],
        );
        let handler = full(b"hdlr", 0, &[&[0; 4], b"vide", &[0; 12], b"VideoHandler\0"]);
        let here = full(b"url ", 1, &[]);
        let source = atom(b"dinf", &[&full(b"dref", 0, &[&words(&[1]), &here])]);
        let start = (kind().len() + self.room() + 8) as u32;
        let count = words(&[total_frames]);
        let table = atom(
            b"stbl",
            &[
                &full(b"stsd", 0, &[&words(&[1]), &self.entry()]),
                &full(b"stts", 0, &[&words(&[1, total_frames, TICKS])]),
                &full(
                    b"stss",
                    0,
                    &[&words(&[self.keys.len() as u32]), &words(&self.keys)],
                ),
                &full(b"stsc", 0, &[&words(&[1, 1, total_frames, 1])]),
                &full(b"stsz", 0, &[&[0; 4], &count, &words(&self.sizes)]),
                &full(b"stco", 0, &[&words(&[1, start])]),
            ],
        );
        let shown = full(b"vmhd", 1, &[&[0; 8]]);
        let info = atom(b"minf", &[&shown, &source, &table]);
        let media = atom(b"mdia", &[&media, &handler, &info]);
        atom(b"moov", &[&about, &atom(b"trak", &[&track, &media])])
    }

    /// How the pictures are encoded.
    fn entry(&self) -> Vec<u8> {
        let [width, height] = [self.params.width, self.params.height].map(|n| n as u16);
        let format = atom(b"avcC", &[&self.format]);
        atom(
            b"avc1",
            &[
                &[0, 0, 0, 0, 0, 0, 0, 1],
                &[0; 16],
                &width.to_be_bytes(),
                &height.to_be_bytes(),
                // 72 dots to the inch, one picture to a sample and no name for the encoder.
                &words(&[0x48_0000, 0x48_0000, 0]),
                &[0, 1],
                &[0; 32],
                &[0, 24, 0xff, 0xff],
                &format,
                &self.colours.atom(),
            ],
        )
    }
}

impl Colours {
    /// Nothing when the encoder didn't say.
    fn atom(&self) -> Vec<u8> {
        let code = |name: &Option<String>| match name.as_deref()? {
            "rgb" => Some(0u16),
            "bt709" => Some(1),
            "bt470bg" => Some(5),
            "smpte170m" => Some(6),
            "bt2020" | "bt2020-ncl" => Some(9),
            "iec61966-2-1" => Some(13),
            _ => None,
        };
        let codes = [&self.primaries, &self.transfer, &self.matrix].map(code);
        let [Some(primaries), Some(transfer), Some(matrix)] = codes else {
            return Vec::new();
        };
        let codes: Vec<u8> = [primaries, transfer, matrix]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect();
        let range = u8::from(self.full_range == Some(true)) << 7;
        atom(b"colr", &[b"nclx", &codes, &[range]])
    }
}

fn kind() -> Vec<u8> {
    atom(b"ftyp", &[b"isom", &words(&[512]), b"isomiso2avc1mp41"])
}

fn words(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_be_bytes()).collect()
}

fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let length = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut atom = Vec::with_capacity(length);
    atom.extend((length as u32).to_be_bytes());
    atom.extend(name);
    for part in parts {
        atom.extend(*part);
    }
    atom
}

/// One with a version, always 0, and flags.
fn full(name: &[u8; 4], flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    let flags = flags.to_be_bytes();
    let parts: Vec<&[u8]> = [&flags[..]].iter().chain(parts).copied().collect();
    atom(name, &parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn params(total_frames: u32) -> Mp4ExportParams {
        Mp4ExportParams::validate(64, 48, 30, total_frames).unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mistle-movie-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let names = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name());
        names.map(|n| n.into_string().unwrap()).collect()
    }

    /// The atoms in `bytes`, by name.
    fn atoms(mut bytes: &[u8]) -> Vec<(&str, &[u8])> {
        let mut list = Vec::new();
        while let Some(length) = bytes.first_chunk() {
            let (atom, rest) = bytes.split_at(u32::from_be_bytes(*length) as usize);
            list.push((std::str::from_utf8(&atom[4..8]).unwrap(), &atom[8..]));
            bytes = rest;
        }
        list
    }

    fn inside<'a>(bytes: &'a [u8], path: &[&str]) -> &'a [u8] {
        path.iter().fold(bytes, |bytes, name| {
            let found = atoms(bytes).into_iter().find(|(n, _)| n == name);
            found.unwrap_or_else(|| panic!("no {name}")).1
        })
    }

    fn numbers(bytes: &[u8]) -> Vec<u32> {
        let words = bytes.chunks_exact(4);
        words
            .map(|w| u32::from_be_bytes(w.try_into().unwrap()))
            .collect()
    }

    #[test]
    fn the_index_comes_first_and_finds_every_picture() {
        let dir = folder("index");
        let target = dir.join("Clip.mp4");
        let mut movie = Movie::create(Destination::chosen(target.clone()), 1, params(3)).unwrap();
        let colours = r#"{"primaries":"bt709","transfer":"iec61966-2-1","matrix":"smpte170m","fullRange":false}"#;
        movie.describe(vec![1, 100, 0, 51], serde_json::from_str(colours).unwrap());
        for (picture, key) in [(&b"first"[..], true), (b"2nd", false), (b"third.", true)] {
            movie.push(picture, key).unwrap();
        }
        assert_eq!(movie.finish().unwrap(), target);
        assert_eq!(names(&dir), ["Clip.mp4"]);
        let file = fs::read(&target).unwrap();
        let order: Vec<_> = atoms(&file).into_iter().map(|(name, _)| name).collect();
        assert_eq!(order, ["ftyp", "moov", "free", "mdat"]);
        let table = inside(&file, &["moov", "trak", "mdia", "minf", "stbl"]);
        assert_eq!(numbers(inside(table, &["stsz"])), [0, 0, 3, 5, 3, 6]);
        assert_eq!(numbers(inside(table, &["stss"])), [0, 2, 1, 3]);
        assert_eq!(numbers(inside(table, &["stts"])), [0, 1, 3, TICKS]);
        let start = numbers(inside(table, &["stco"]))[2] as usize;
        assert_eq!(&file[start..], b"first2ndthird.");
        // The entry's own fields come before what it holds.
        let entry = &inside(&inside(table, &["stsd"])[8..], &["avc1"])[78..];
        assert_eq!(inside(entry, &["avcC"]), [1, 100, 0, 51]);
        assert_eq!(inside(entry, &["colr"]), b"nclx\0\x01\0\x0d\0\x06\0");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_clip_that_is_not_whole_leaves_nothing_behind() {
        let dir = folder("part");
        let target = dir.join("Clip.mp4");
        fs::write(&target, "an older one").unwrap();
        let mut movie = Movie::create(Destination::chosen(target.clone()), 1, params(2)).unwrap();
        movie.describe(vec![1], Colours::default());
        movie.push(b"first", true).unwrap();
        assert_eq!(names(&dir).len(), 2);
        assert!(movie.finish().is_err());
        assert_eq!(names(&dir), ["Clip.mp4"]);
        assert_eq!(fs::read(&target).unwrap(), b"an older one");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_came_after_the_question_is_left_alone() {
        let dir = folder("meanwhile");
        let target = dir.join("Clip.mp4");
        let finish = |movie: &mut Option<Movie>| {
            let mut movie = movie.take().unwrap();
            movie.describe(vec![1], Colours::default());
            movie.push(b"only", true).unwrap();
            movie.finish()
        };
        let begin = || Movie::create(Destination::chosen(target.clone()), 1, params(1)).ok();
        let mut movie = begin();
        fs::write(&target, "from elsewhere").unwrap();
        let kind = finish(&mut movie).unwrap_err().kind();
        assert_eq!(kind, io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"from elsewhere");
        assert_eq!(names(&dir), ["Clip.mp4"]);
        // This one was there when the user said yes.
        assert_eq!(finish(&mut begin()).unwrap(), target);
        assert_ne!(fs::read(&target).unwrap(), b"from elsewhere");
        assert_eq!(names(&dir), ["Clip.mp4"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_longest_clip_has_room_for_its_index() {
        let dir = folder("long");
        let most = home_win::video::MAX_TOTAL_FRAMES;
        let mut movie =
            Movie::create(Destination::chosen(dir.join("Clip.mp4")), 1, params(most)).unwrap();
        movie.describe(vec![0; 256], Colours::default());
        for _ in 0..most {
            movie.push(&[0], true).unwrap();
        }
        assert!(movie.finish().is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn colours_nobody_named_are_left_out() {
        assert!(Colours::default().atom().is_empty());
        let odd: Colours =
            serde_json::from_str(r#"{"primaries":"smpte432","matrix":null}"#).unwrap();
        assert!(odd.atom().is_empty());
    }
}
