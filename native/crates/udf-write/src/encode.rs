use crate::REV;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) fn put(dst: &mut [u8], i: usize, src: &[u8]) {
    dst[i..i + src.len()].copy_from_slice(src);
}
pub(crate) fn u16_at(dst: &mut [u8], i: usize, v: u16) {
    put(dst, i, &v.to_le_bytes())
}
pub(crate) fn u32_at(dst: &mut [u8], i: usize, v: u32) {
    put(dst, i, &v.to_le_bytes())
}
pub(crate) fn u64_at(dst: &mut [u8], i: usize, v: u64) {
    put(dst, i, &v.to_le_bytes())
}

pub(crate) fn charset(dst: &mut [u8], i: usize) {
    put(dst, i + 1, b"OSTA Compressed Unicode")
}

pub(crate) fn implementation(dst: &mut [u8], i: usize) {
    put(dst, i + 1, b"*BD2ISO");
    dst[i + 24] = 6; // Windows NT family
}

pub(crate) fn udf_id(dst: &mut [u8], i: usize, name: &[u8]) {
    put(dst, i + 1, name);
    u16_at(dst, i + 24, REV);
    dst[i + 26] = 6;
}

pub(crate) fn domain(dst: &mut [u8], i: usize) {
    put(dst, i + 1, b"*OSTA UDF Compliant");
    u16_at(dst, i + 24, REV);
    dst[i + 26] = 1; // HardWriteProtect
}

pub(crate) fn cs0(s: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    if s.chars().all(|c| c as u32 <= 255) {
        bytes.push(8);
        bytes.extend(s.chars().map(|c| c as u8));
    } else {
        bytes.push(16);
        bytes.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
    }
    bytes
}

pub(crate) fn is_invalid(c: char) -> bool {
    c.is_control() || matches!(c, '\u{feff}' | '\u{fffe}' | '\u{ffff}')
}

/// Check the 128-byte LogicalVolumeIdentifier without silently shortening it.
pub fn validate_label(label: &str) -> Result<(), String> {
    if label.trim().is_empty() {
        return Err("The UDF volume label is empty".into());
    }
    if label.chars().any(is_invalid) {
        return Err(
            "The volume label contains a control character or a reserved Unicode value".into(),
        );
    }
    let encoded = cs0(label).len();
    if encoded > 127 {
        return Err(format!(
            "The UDF volume label needs {} bytes including the length field. The maximum is 128.",
            encoded + 1
        ));
    }
    Ok(())
}

/// The PVD and file set name have 32-byte slots. The logical volume keeps the
/// complete title, regardless of the short identifier.
pub fn short_label(label: &str) -> String {
    let mut wide = false;
    let mut units = 0;
    label
        .chars()
        .take_while(|c| {
            wide |= *c as u32 > 255;
            units += c.len_utf16();
            units * if wide { 2 } else { 1 } <= 30
        })
        .collect()
}

pub(crate) fn dstring<const N: usize>(s: &str) -> [u8; N] {
    let mut dst = [0; N];
    if !s.is_empty() {
        let bytes = cs0(s);
        debug_assert!(bytes.len() < N);
        put(&mut dst, 0, &bytes);
        dst[N - 1] = bytes.len() as u8;
    }
    dst
}

pub(crate) fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// UDF local timestamp using the UTC offset +00:00.
pub(crate) fn timestamp(t: Duration) -> Result<[u8; 12], String> {
    let mut days = t.as_secs() / 86_400;
    let mut year = 1970_u16;
    let leap = |y: u16| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    loop {
        let n = if leap(year) { 366 } else { 365 };
        if days < n {
            break;
        }
        days -= n;
        year += 1;
        if year > 9999 {
            return Err("The current date is outside the UDF timestamp range".into());
        }
    }
    let mut month = 1;
    for n in [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ] {
        if days < n {
            break;
        }
        days -= n;
        month += 1;
    }
    let secs = t.as_secs();
    let us = t.subsec_micros();
    let mut b = [0; 12];
    u16_at(&mut b, 0, 0x1000);
    u16_at(&mut b, 2, year);
    b[4..].copy_from_slice(&[
        month,
        (days + 1) as u8,
        (secs / 3600 % 24) as u8,
        (secs / 60 % 60) as u8,
        (secs % 60) as u8,
        (us / 10_000) as u8,
        (us / 100 % 100) as u8,
        (us % 100) as u8,
    ]);
    Ok(b)
}
