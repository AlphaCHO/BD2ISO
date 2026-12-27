//! SHA-256 from the Windows system provider. Independent, in-memory digests
//! for consecutive file blocks, never a sidecar or part of the ISO.
use std::{
    collections::BTreeMap,
    ffi::c_void,
    io,
    ptr::{null, null_mut},
};

pub(crate) type Digest = [u8; 32];
pub(crate) type Snapshot = BTreeMap<String, Vec<Digest>>;

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        handle: *mut *mut c_void,
        algorithm: *const u16,
        provider: *const u16,
        flags: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(handle: *mut c_void, flags: u32) -> i32;
    fn BCryptHash(
        handle: *mut c_void,
        secret: *const u8,
        secret_length: u32,
        input: *const u8,
        length: u32,
        output: *mut u8,
        output_length: u32,
    ) -> i32;
}
fn check(status: i32) -> io::Result<()> {
    if status < 0 {
        Err(io::Error::other(format!(
            "Windows SHA-256 error 0x{status:08X}"
        )))
    } else {
        Ok(())
    }
}
pub(crate) struct Sha256(*mut c_void);
impl Sha256 {
    pub(crate) fn new() -> io::Result<Self> {
        let mut handle = null_mut();
        let algorithm: [u16; 7] = (*b"SHA256\0").map(u16::from);
        // SAFETY: the identifier is NUL-terminated. On success we own the handle.
        check(unsafe { BCryptOpenAlgorithmProvider(&mut handle, algorithm.as_ptr(), null(), 0) })?;
        Ok(Self(handle))
    }
    pub(crate) fn hash(&self, bytes: &[u8]) -> io::Result<Digest> {
        let n =
            u32::try_from(bytes.len()).map_err(|_| io::Error::other("SHA-256 block too large"))?;
        let mut digest = [0; 32];
        // SAFETY: no key, a borrowed input and a distinct fixed-size output.
        // The synchronous call retains neither pointer.
        check(unsafe {
            BCryptHash(
                self.0,
                null(),
                0,
                bytes.as_ptr(),
                n,
                digest.as_mut_ptr(),
                32,
            )
        })?;
        Ok(digest)
    }
}
impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: this instance exclusively owns the open algorithm handle.
        unsafe {
            BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_provider_matches_standard_vectors() {
        let provider = Sha256::new().unwrap();
        for (bytes, expected) in [
            (
                b"abc".as_slice(),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                &[],
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
        ] {
            let hash = provider.hash(bytes).unwrap();
            assert_eq!(hash.map(|b| format!("{b:02x}")).join(""), expected);
        }
    }
}
