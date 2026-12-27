use super::*;
use crate::address::*;
use crate::encode::*;
use std::time::Duration;

fn file(name: &str, size: u64) -> Entry {
    Entry {
        path: name.to_owned(),
        size,
        is_dir: false,
    }
}
fn dir(name: &str) -> Entry {
    Entry {
        is_dir: true,
        ..file(name, 0)
    }
}
fn word(src: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(src[offset..offset + 2].try_into().unwrap())
}
fn dword(src: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(src[offset..offset + 4].try_into().unwrap())
}
fn sector(src: &[u8], pos: u32) -> &[u8] {
    &src[pos as usize * BLOCK..(pos as usize + 1) * BLOCK]
}

#[test]
fn checksum_vectors() {
    assert_eq!(tag::crc(b"123456789"), 0x31c3);
    let mut b = [0; 512];
    tag::seal(&mut b, 8, 64);
    assert_eq!(
        b[..16],
        [8, 0, 3, 0, 0x3d, 0, 1, 0, 0, 0, 0xf0, 1, 0x40, 0, 0, 0]
    );
}

#[test]
fn cs0_fixed_and_variable() {
    assert_eq!(dstring::<6>("éA"), [8, 0xe9, 65, 0, 0, 3]);
    assert_eq!(dstring::<6>("文A"), [16, 0x65, 0x87, 0, 65, 5]);
    assert_eq!(cs0("文A"), [16, 0x65, 0x87, 0, 65]);
    assert_eq!(dstring::<2>(""), [0, 0]);
    assert!(validate_label(&"A".repeat(126)).is_ok());
    assert!(validate_label(&"A".repeat(127)).is_err());
    assert!(validate_label(&"光".repeat(63)).is_ok());
    assert!(validate_label(&"光".repeat(64)).is_err());
    assert!(validate_label("    ").is_err());
    assert!(validate_label("x\u{feff}").is_err());
    assert_eq!(short_label(&"蓝".repeat(32)), "蓝".repeat(15));
    assert_eq!(short_label("abcdefghijklmnop中文"), "abcdefghijklmnop");
}

#[test]
fn timestamp_handles_gregorian_centuries() {
    assert_eq!(
        timestamp(Duration::ZERO).unwrap(),
        [0, 16, 0xb2, 7, 1, 1, 0, 0, 0, 0, 0, 0]
    );
    let leap_day = timestamp(Duration::from_micros(951_827_696_123_456)).unwrap();
    assert_eq!(leap_day, [0, 16, 0xd0, 7, 2, 29, 12, 34, 56, 12, 34, 56]);
    assert_eq!(
        &timestamp(Duration::from_secs(4_107_542_400)).unwrap()[4..6],
        &[3, 1]
    );
}

#[test]
fn boundaries_and_duplicate_paths_rejected() {
    for input in [
        vec![file("f", u64::MAX)],
        vec![file("f", u32::MAX as u64 * SECTOR as u64)],
        vec![file("/f", 0)],
        vec![file("a//b", 0)],
        vec![file("..", 0)],
        vec![file("BDMV/missing", 0)],
        vec![file("f", 1), file("f/a", 2)],
        vec![dir("a"), file("a", 0)],
        vec![file(&"a".repeat(255), 0)],
        vec![file(&"界".repeat(128), 0)],
    ] {
        assert!(plan(&input, "Test").is_err(), "{input:?}")
    }
    assert!(
        plan(
            &[file(&"a".repeat(254), 0), file(&"界".repeat(127), 0)],
            "Disc"
        )
        .is_ok()
    );
}

#[test]
fn actual_bytes_and_unordered_input() {
    let label = "North-Star: Open Horizons - 4K Ultra HD";
    let p = plan(
        &[
            file("BDMV/b", 2049),
            dir("CERTIFICATE"),
            file("BDMV/a", 1),
            dir("BDMV"),
            file("BDMV/d", 2048),
            file("BDMV/c", 2047),
            file("BDMV/空", 0),
        ],
        label,
    )
    .unwrap();
    let mut bytes = Vec::new();
    let mut calls = vec![];
    p.write(&mut bytes, |name, size, out| {
        calls.push(name.to_owned());
        out.resize(out.len() + size as usize, calls.len() as u8);
        Ok(())
    })
    .unwrap();
    assert_eq!(calls, ["BDMV/a", "BDMV/b", "BDMV/c", "BDMV/d", "BDMV/空"]);
    assert_eq!(p.size(), bytes.len() as u64);
    assert_eq!(p.size() % 65536, 0);
    assert_eq!(&sector(&bytes, 16)[1..6], b"BEA01");
    assert_eq!(&sector(&bytes, 17)[1..6], b"NSR03");
    assert_eq!(&sector(&bytes, 18)[1..6], b"TEA01");
    for lba in [256, p.last.0 - 256, p.last.0] {
        let a = sector(&bytes, lba);
        assert_eq!(word(a, 0), 2);
        assert_eq!(dword(a, 12), lba);
        assert_eq!(dword(a, 20), 32);
        assert_eq!(dword(a, 28), p.last.0 - 255);
    }
    for vds in [MAIN, p.reserve()] {
        let info = sector(&bytes, vds.0 + 1);
        let vd = sector(&bytes, vds.0 + 3);
        assert_eq!(word(vd, 0), 6);
        assert_eq!(&vd[85..85 + label.len()], label.as_bytes());
        assert_eq!(vd[211] as usize, label.len() + 1);
        assert_eq!(word(vd, 240), 0x250);
        assert_eq!(vd[84..212], info[116..244]);
        assert_eq!(dword(vd, 446 + 44), p.mirror.0);
        assert_eq!(dword(vd, 446 + 48), u32::MAX);
        assert_eq!(vd[446 + 58], 1);
    }
    let first = PARTITION.0 + ALIGN;
    let fsd = sector(&bytes, first);
    assert_eq!(word(fsd, 0), 256);
    assert_eq!(&fsd[112..240], &p.label);
    assert_eq!(dword(fsd, 404), 1);
    assert_eq!(word(fsd, 408), 1);
    for i in 0..p.meta_blocks {
        assert_eq!(
            sector(&bytes, first + i),
            sector(&bytes, first + p.mirror.0 + i)
        )
    }
    let mut data = first + p.meta_blocks;
    for (i, n) in [1, 2049, 2047, 2048].into_iter().enumerate() {
        let begin = data as usize * BLOCK;
        data += blocks(n as u64) as u32;
        assert!(bytes[begin..begin + n].iter().all(|&b| b == i as u8 + 1));
        assert!(
            bytes[begin + n..data as usize * BLOCK]
                .iter()
                .all(|&b| b == 0)
        );
    }
}

#[test]
fn directories_cross_block_boundaries_without_lost_fids() {
    let files: Vec<_> = (0..720)
        .map(|n| file(&format!("FILE-{n:03}-封面.jpg"), 0))
        .collect();
    let p = plan(&files, "目录测试").unwrap();
    let mut buffer = Vec::new();
    directory::write(&mut buffer, &p.nodes, &p.nodes[0]).unwrap();
    let mut pos = 0;
    for node in &p.nodes {
        let f = &buffer[pos..];
        assert_eq!(word(f, 0), 257);
        assert!(pos % BLOCK <= BLOCK - 16);
        assert_eq!(dword(f, 12), 2 + (pos / BLOCK) as u32);
        assert_eq!(dword(f, 24), node.icb.0);
        assert_eq!(dword(f, 32), node.unique);
        let start = 38 + word(f, 36) as usize;
        let end = start + f[19] as usize;
        assert_eq!(f[start..end], node.name);
        pos += end.next_multiple_of(4);
    }
    assert_eq!(pos as u64, p.nodes[0].size);
    assert!(buffer[pos..].iter().all(|&b| b == 0));
}

#[test]
fn large_files_use_contiguous_segments_and_metadata_continuations() {
    let max = extent::MAX;
    for (size, parts) in [
        (0, 0),
        (1, 1),
        (max, 1),
        (max + 1, 2),
        (1 << 30, 2),
        ((1 << 32) - 1, 5),
        (1 << 32, 5),
        ((1 << 32) + 1, 5),
        (79 << 30, 80),
        (114 * max, 114),
        (114 * max + 1, 115),
        (239 * max, 239),
        (239 * max + 1, 240),
        (4_000 * max, 4000),
    ] {
        let p = plan(&[file("00000.m2ts", size)], "Large").unwrap();
        let mut md = Vec::new();
        metadata::write(&mut md, &p, false).unwrap();
        let mut pos = p.nodes[1].icb.0;
        let mut described = 0;
        let mut segments = 0;
        loop {
            let b = sector(&md, ALIGN + pos);
            let start = match word(b, 0) {
                266 => 216,
                258 => 24,
                id => panic!("unexpected {id}"),
            };
            let end = start + dword(b, start - 4) as usize;
            assert_eq!(word(b, 10) as usize, end - 16);
            for i in (start..end).step_by(16) {
                let length = dword(b, i);
                if length >> 30 == 3 {
                    assert_eq!(i + 16, end);
                    assert_eq!(length & 0x3fff_ffff, SECTOR);
                    assert_eq!(dword(b, i + 4), pos + 1);
                    assert_eq!(word(b, i + 8), 1);
                    break;
                }
                assert_eq!(length as u64, max.min(size - described));
                assert_eq!(
                    dword(b, i + 4),
                    p.nodes[1].file_data.0 + blocks(described) as u32
                );
                assert_eq!(word(b, i + 8), 0);
                described += length as u64;
                segments += 1;
            }
            if described >= size {
                break;
            }
            pos += 1;
        }
        assert_eq!(segments, parts);
        assert_eq!(described, size);
        assert_eq!((pos - p.nodes[1].icb.0) as u64, extent::continuations(size));
        assert_eq!(md.len(), (p.meta_blocks + ALIGN) as usize * BLOCK);
    }
}

#[test]
fn cancellation_stops_before_later_data() {
    let p = plan(&[file("a", 10), file("b", 20)], "Disc").unwrap();
    let mut out = Vec::new();
    let e = p
        .write(&mut out, |name, _, _| {
            assert_eq!(name, "a");
            Err(std::io::ErrorKind::Interrupted.into())
        })
        .unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::Interrupted);
    assert!((out.len() as u64) < p.size());
}
