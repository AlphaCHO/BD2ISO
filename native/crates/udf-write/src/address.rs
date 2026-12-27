//! Separate addresses avoid mixing a volume sector number with a partition LBN.
use crate::SECTOR;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Lba(pub u32);
#[derive(Debug, Clone, Copy)]
pub(crate) struct PhysicalLbn(pub u32);
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MetadataLbn(pub u32);

pub(crate) const MAIN: Lba = Lba(32);
pub(crate) const INTEGRITY: Lba = Lba(64);
pub(crate) const PARTITION: Lba = Lba(288);
pub(crate) const PRIMARY: PhysicalLbn = PhysicalLbn(0);

impl PhysicalLbn {
    pub fn absolute(self) -> Lba {
        // plan() checks the partition end and volume tail before returning.
        Lba(PARTITION.0 + self.0)
    }
}

pub(crate) fn narrow(n: u64) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| "Image exceeds the UDF sector address range".to_owned())
}

pub(crate) fn blocks(size: u64) -> u64 {
    size.div_ceil(SECTOR as u64)
}
