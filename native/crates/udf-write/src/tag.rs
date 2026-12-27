//! ECMA-167 3/7.2 descriptor tag. CRC-16, generator x^16 + x^12 + x^5 + 1,
//! initial remainder zero. Only the descriptor body is covered.
use crate::encode::{u16_at, u32_at};

pub(crate) fn crc(bytes: &[u8]) -> u16 {
    let mut r = 0_u16;
    for b in bytes {
        r ^= (*b as u16) << 8;
        for _ in 0..8 {
            r = if r & 0x8000 != 0 {
                (r << 1) ^ 0x1021
            } else {
                r << 1
            };
        }
    }
    r
}

pub(crate) fn seal(bytes: &mut [u8], id: u16, location: u32) {
    let checksum = crc(&bytes[16..]);
    let length = (bytes.len() - 16) as u16;
    u16_at(bytes, 0, id);
    u16_at(bytes, 2, 3);
    bytes[4] = 0;
    u16_at(bytes, 6, 1);
    u16_at(bytes, 8, checksum);
    u16_at(bytes, 10, length);
    u32_at(bytes, 12, location);
    bytes[4] = bytes[..16].iter().copied().fold(0, u8::wrapping_add);
}
