//! The few operations where std does not expose Windows' required semantics.
use std::{
    ffi::c_void,
    fs::File,
    io,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
};
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetFileInformationByHandle(
        handle: *mut c_void,
        class: i32,
        info: *mut c_void,
        bytes: u32,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        avail: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetVolumePathNameW(path: *const u16, root: *mut u16, len: u32) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        n: u32,
        serial: *mut u32,
        max: *mut u32,
        flags: *mut u32,
        fs: *mut u16,
        len: u32,
    ) -> i32;
    fn GetFileInformationByHandle(handle: *mut c_void, info: *mut HandleInfo) -> i32;
}
#[repr(C)]
#[derive(Default)]
struct HandleInfo {
    attrs: u32,
    times: [u32; 6],
    volume: u32,
    size_high: u32,
    size_low: u32,
    links: u32,
    index_high: u32,
    index_low: u32,
}
pub fn identity(file: &File) -> io::Result<(u32, u32, u32)> {
    let mut info = HandleInfo::default();
    // SAFETY: The file owns the live handle and info matches BY_HANDLE_FILE_INFORMATION.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((info.volume, info.index_high, info.index_low))
}
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}
// The same exclusive handle stays live through sync, direct readback and rename.
// A retry must not follow a reparse point even if it leads back to the old file.
pub fn staging(path: &Path, new: bool) -> io::Result<File> {
    const READ_DELETE: u32 = 0x8001_0000; // GENERIC_READ | DELETE
    const WRITE: u32 = 0x4000_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let file = File::options()
        .read(true)
        .write(new)
        .create_new(new)
        .access_mode(if new {
            READ_DELETE | WRITE
        } else {
            READ_DELETE
        })
        .custom_flags(OPEN_REPARSE_POINT)
        .share_mode(0)
        .open(path)?;
    if !new {
        ordinary(&file)?;
    }
    Ok(file)
}

pub fn ordinary(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other("Expected an ordinary ISO file."));
    }
    Ok(())
}

/// Reserve physical storage without advancing EOF. A truncated write can
/// still be detected by comparing the actual file length with the layout.
pub fn reserve(file: &File, size: u64) -> io::Result<bool> {
    const FILE_ALLOCATION_INFO: i32 = 5;
    let mut bytes = i64::try_from(size).map_err(|_| io::Error::other("ISO too large"))?;
    // SAFETY: FILE_ALLOCATION_INFO is one aligned LARGE_INTEGER, passed by
    // value through its address to this synchronous call on our new file.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FILE_ALLOCATION_INFO,
            (&raw mut bytes).cast(),
            size_of::<i64>() as u32,
        )
    } != 0
    {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        // Some remote and removable filesystems do not implement this class.
        Some(1 | 50 | 87 | 120) => Ok(false),
        _ => Err(error), // including quota, permissions and disk full
    }
}

pub fn discard(file: &File) -> io::Result<()> {
    const FILE_DISPOSITION_INFO: i32 = 4;
    let mut delete = 1_u8;
    // SAFETY: FILE_DISPOSITION_INFO holds a single Win32 BOOLEAN. Delete only
    // this newly created, incomplete file on close, never a path replacement.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FILE_DISPOSITION_INFO,
            (&raw mut delete).cast(),
            size_of::<u8>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn publish(src: &File, dst: &Path) -> io::Result<()> {
    const FILE_RENAME_INFO: i32 = 3;
    // FILE_RENAME_INFO with room for the entire Windows extended path.
    // https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_rename_info
    #[repr(C)]
    struct RenameInfo {
        replace_or_flags: u32,
        root_directory: *mut c_void,
        name_bytes: u32,
        name: [u16; 32768],
    }
    let name = wide(dst);
    if !dst.is_absolute() || name.len() > 32768 || name[..name.len() - 1].contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid ISO destination path.",
        ));
    }
    let mut info = RenameInfo {
        replace_or_flags: 0,
        root_directory: std::ptr::null_mut(),
        name_bytes: ((name.len() - 1) * 2) as u32,
        name: [0; 32768],
    };
    info.name[..name.len()].copy_from_slice(&name);
    let length = std::mem::offset_of!(RenameInfo, name) + name.len() * 2;
    // SAFETY: The exclusively held DELETE-capable handle is the one just
    // verified. The ABI-aligned buffer contains a complete absolute UTF-16
    // path. Its length field excludes the NUL, its buffer includes the NUL.
    if unsafe {
        SetFileInformationByHandle(
            src.as_raw_handle(),
            FILE_RENAME_INFO,
            (&raw mut info).cast(),
            length as u32,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
pub fn capacity(dir: &Path, size: u64) -> Result<(), String> {
    let dir = wide(dir);
    let mut available = 0u64;
    let mut root = vec![0u16; 32768];
    let mut fs = [0u16; 64];
    // SAFETY: Both output strings have explicit capacities and all optional outputs are null.
    unsafe {
        use std::ptr::null_mut as null;
        if GetDiskFreeSpaceExW(dir.as_ptr(), &mut available, null(), null()) == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        if GetVolumePathNameW(dir.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0
            && GetVolumeInformationW(
                root.as_ptr(),
                null(),
                0,
                null(),
                null(),
                null(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            ) != 0
            && String::from_utf16_lossy(&fs).starts_with("FAT")
            && size > u32::MAX as u64
        {
            return Err(
                "This volume cannot store a file of 4 GiB or more. Choose NTFS or exFAT.".into(),
            );
        }
    }
    if size > available {
        return Err(format!(
            "Insufficient free space. Need {size} bytes, have {available}."
        ));
    }
    Ok(())
}
