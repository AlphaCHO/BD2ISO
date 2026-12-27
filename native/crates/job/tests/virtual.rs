//! Cross-check the writer against the independent reader. Never create movie
//! files on disk. The large-file test models the stream as an unreadable gap.
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use udf_write::{Entry, plan};

fn directories() -> Vec<Entry> {
    ["BDMV", "BDMV/STREAM", "BDMV/empty"]
        .into_iter()
        .map(|path| Entry {
            path: path.to_owned(),
            is_dir: true,
            size: 0,
        })
        .collect()
}

#[test]
fn directory_spanning_many_metadata_sectors() {
    let mut entries = directories();
    for i in 0..777 {
        entries.push(Entry {
            path: format!("BDMV/STREAM/中 {i:04}{}.m2ts", "b".repeat(i % 64)),
            is_dir: false,
            size: (i * 27 % 2050) as u64,
        });
    }
    let label = "North-Star: Open Horizons - 4K Ultra HD";
    let layout = plan(&entries, label).unwrap();
    let mut image = Vec::new();
    layout
        .write(&mut image, |_, len, w| {
            w.write_all(&vec![0xa7; len as usize])
        })
        .unwrap();
    let parsed = udf_read::read(&mut Cursor::new(&image)).unwrap();
    assert_eq!(parsed.entries.len(), entries.len());
    assert_eq!(parsed.label, label);
    for entry in &parsed.entries {
        let expected = entries.iter().find(|x| x.path == entry.path).unwrap();
        assert_eq!(entry.size, expected.size);
        assert_eq!(entry.is_dir, expected.is_dir);
        for span in &entry.extents {
            assert!(
                image[span.offset as usize..][..span.length as usize]
                    .iter()
                    .all(|&b| b == 0xa7)
            );
        }
    }
}

#[derive(Default)]
struct VirtualDisc {
    head: Vec<u8>,
    tail: Vec<u8>,
    gap: u64,
    at: u64,
}

impl Write for VirtualDisc {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let dst = if self.gap == 0 {
            &mut self.head
        } else {
            &mut self.tail
        };
        dst.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for VirtualDisc {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let head_size = self.head.len() as u64;
        let n = if self.at < head_size {
            (&self.head[self.at as usize..]).read(dst)?
        } else {
            let offset = self.at - head_size;
            assert!(
                offset >= self.gap,
                "structural check tried to read the movie"
            );
            (&self.tail[(offset - self.gap) as usize..]).read(dst)?
        };
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for VirtualDisc {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.at = match pos {
            SeekFrom::Start(n) => n,
            SeekFrom::End(0) => self.head.len() as u64 + self.tail.len() as u64 + self.gap,
            _ => return Err(io::ErrorKind::Unsupported.into()),
        };
        Ok(self.at)
    }
}

#[test]
fn exact_large_file_boundaries_and_chained_allocation_descriptors() {
    const SEGMENT: u64 = (1 << 30) - (1 << 16);
    for size in [
        SEGMENT - 1,
        SEGMENT,
        SEGMENT + 1,
        1 << 30,
        (1 << 32) - 1,
        1 << 32,
        (1 << 32) + 1,
        79 << 30,
        132_000_000_011,
        300_000_000_009,
    ] {
        let mut entries = directories();
        entries.push(Entry {
            path: "BDMV/STREAM/00001.m2ts".into(),
            is_dir: false,
            size,
        });
        let layout = plan(&entries, "Big volume").unwrap();
        let mut image = VirtualDisc::default();
        layout
            .write(&mut image, |_, len, w| {
                assert_eq!(w.gap, 0);
                w.gap = len;
                Ok(())
            })
            .unwrap();
        assert_eq!(image.seek(SeekFrom::End(0)).unwrap(), layout.size());
        let parsed = udf_read::read(&mut image).unwrap();
        let video = parsed.entries.iter().find(|x| !x.is_dir).unwrap();
        assert_eq!(video.size, size);
        assert_eq!(video.extents.len() as u64, size.div_ceil(SEGMENT));
        let mut offset = image.head.len() as u64;
        let mut remaining = size;
        for span in &video.extents {
            assert_eq!(span.offset, offset);
            assert_eq!(span.length, remaining.min(SEGMENT));
            offset += span.length;
            remaining -= span.length;
        }
        assert_eq!(remaining, 0);
    }
}

const BLOCK: usize = 2048;

fn field(src: &[u8], at: usize) -> usize {
    u32::from_le_bytes(src[at..at + 4].try_into().unwrap()) as usize
}

// A deliberately corrupted descriptor with fresh checksums distinguishes
// byte corruption from semantic errors, such as an out-of-range address.
fn retag(descriptor: &mut [u8]) {
    let used = u16::from_le_bytes([descriptor[10], descriptor[11]]) as usize;
    let mut crc = 0u16;
    for &byte in &descriptor[16..16 + used] {
        for n in (0..8).rev() {
            let bit = ((crc >> 15) as u8) ^ ((byte >> n) & 1);
            crc = (crc << 1) ^ (0x1021 * u16::from(bit));
        }
    }
    descriptor[8..10].copy_from_slice(&crc.to_le_bytes());
    descriptor[4] = 0;
    descriptor[4] = descriptor[..16].iter().copied().fold(0, u8::wrapping_add);
}

#[test]
fn individually_corrupt_redundant_structures_and_point_file_outside_partition() {
    let mut entries = directories();
    entries.push(Entry {
        path: "BDMV/STREAM/movie.m2ts".into(),
        is_dir: false,
        size: 2049,
    });
    let layout = plan(&entries, "Volume").unwrap();
    let mut image = Vec::new();
    layout
        .write(&mut image, |_, len, w| w.write_all(&vec![42; len as usize]))
        .unwrap();
    let parse = |bytes: &[u8]| udf_read::read(&mut Cursor::new(bytes));
    parse(&image).unwrap();
    let main = field(&image, 256 * BLOCK + 20);
    let backup = field(&image, 256 * BLOCK + 28);
    let last = image.len() / BLOCK - 1;
    let find = |kind: u8| {
        (main..main + 6)
            .find(|n| image[*n * BLOCK..][..2] == [kind, 0])
            .unwrap()
            * BLOCK
    };
    let partition = field(&image, find(5) + 188);
    let lv = find(6);
    let integrity = field(&image, lv + 436);
    let map = if image[lv + 440] == 1 {
        lv + 446
    } else {
        lv + 440
    };
    // Metadata FE with a short_ad. Locate each data copy without consulting
    // any layout internals. Both streams must contain the same EFE bytes.
    let copies = [map + 40, map + 44].map(|p| {
        let fe = (partition + field(&image, p)) * BLOCK;
        let fixed = if image[fe] == 5 { 176 } else { 216 };
        (partition + field(&image, fe + fixed + 4)) * BLOCK
    });
    for at in [
        (last - 256) * BLOCK + 4,
        last * BLOCK + 20,
        lv + 84,
        integrity * BLOCK + 28,
        backup * BLOCK + 88,
        copies[0] + 112,
        copies[1] + 112,
    ] {
        image[at] ^= 1;
        assert!(parse(&image).is_err(), "corruption accepted at byte {at}");
        image[at] ^= 1;
    }

    // Change a reserved VDS copy but leave its tag and CRC valid.
    let mut divergent = image.clone();
    divergent[backup * BLOCK + 88] ^= 1;
    retag(&mut divergent[backup * BLOCK..]);
    assert!(parse(&divergent).unwrap_err().contains("reserve"));

    for base in copies {
        let efe = image[base..]
            .as_chunks::<BLOCK>()
            .0
            .iter()
            .position(|s| s[..2] == [10, 1] && s[27] == 5)
            .unwrap();
        let descriptor = &mut image[base + efe * BLOCK..];
        descriptor[220..224].copy_from_slice(&u32::MAX.to_le_bytes());
        retag(descriptor);
    }
    let error = parse(&image).unwrap_err();
    assert!(
        error.contains("overflow") || error.contains("outside"),
        "{error}"
    );
}
