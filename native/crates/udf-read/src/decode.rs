use crate::{Checked, ensure};

// Fixed fields only. Callers first bound each variable-size record.
pub fn word(src: &[u8], pos: usize) -> u16 {
    u16::from_le_bytes(src[pos..pos + 2].try_into().unwrap())
}

pub fn dword(src: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(src[pos..pos + 4].try_into().unwrap())
}

pub fn qword(src: &[u8], pos: usize) -> u64 {
    u64::from_le_bytes(src[pos..pos + 8].try_into().unwrap())
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// ECMA-167 descriptor tag. The caller supplies the actual descriptor length,
/// never inferred from the stored CRC length.
pub fn tag(src: &[u8], id: u16, location: u32, length: usize) -> Checked<()> {
    if length < 16 || length > src.len() || usize::from(word(src, 10)) != length - 16 {
        return Err(format!(
            "Invalid UDF descriptor {id} length at block {location}"
        ));
    }
    let check = src[..16]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .fold(0u8, |a, (_, b)| a.wrapping_add(*b));
    if word(src, 0) != id
        || word(src, 2) != 3
        || src[4] != check
        || src[5] != 0
        || dword(src, 12) != location
        || word(src, 8) != crc16(&src[16..length])
    {
        return Err(format!(
            "UDF descriptor {id} tag, address or CRC mismatch at block {location}"
        ));
    }
    Ok(())
}

pub fn cs0(encoded: &[u8]) -> Checked<String> {
    let Some((&id, body)) = encoded.split_first() else {
        return Err("Missing CS0 string".into());
    };
    let text: String = match id {
        8 => body.iter().copied().map(char::from).collect(),
        16 if body.len().is_multiple_of(2) => {
            let units = body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_be_bytes([p[0], p[1]]));
            char::decode_utf16(units)
                .collect::<Result<_, _>>()
                .map_err(|_| "Malformed CS0 text")?
        }
        _ => return Err("Invalid UDF CS0 compression or length".into()),
    };
    ensure(
        !text.is_empty() && !text.contains('\0'),
        "Empty or null-containing UDF text",
    )?;
    Ok(text)
}

pub fn label(field: &[u8]) -> Checked<String> {
    let (&len, bytes) = field.split_last().ok_or("Missing UDF volume label")?;
    let len = usize::from(len);
    ensure(
        len <= bytes.len() && bytes[len..].iter().all(|b| *b == 0),
        "Invalid UDF d-string length or padding",
    )?;
    cs0(&bytes[..len])
}

pub fn identifier(src: &[u8], at: usize, name: &[u8]) -> Checked<()> {
    let value = &src[at + 1..at + 24];
    ensure(
        value.starts_with(name) && value[name.len()..].iter().all(|&c| c == 0),
        "Wrong UDF entity identifier",
    )
}

pub fn domain(src: &[u8], at: usize) -> Checked<()> {
    identifier(src, at, b"*OSTA UDF Compliant")?;
    ensure(word(src, at + 24) == 0x0250, "Expected UDF revision 2.50")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crc_and_known_tag() {
        assert_eq!(crc16(b"123456789"), 0x31c3);
        let mut bytes = [2, 0, 3, 0, 7, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0];
        tag(&bytes, 2, 256, 16).unwrap();
        bytes[4] += 1;
        assert!(tag(&bytes, 2, 256, 16).is_err());
    }
    #[test]
    fn dstrings_and_fids_are_distinct() {
        assert_eq!(
            label(&[16, 0x4e, 0x2d, 0x65, 0x87, 0, 0, 5]).unwrap(),
            "中文"
        );
        assert_eq!(cs0(&[8, 0xc9]).unwrap(), "É");
        for invalid in [&[8, 0, 2][..], &[16, 1, 2], &[8, 65, 8], &[8, 65, 66, 2]] {
            assert!(label(invalid).is_err());
        }
        assert!(cs0(&[16, 0xd8, 0x00]).is_err());
    }
}
