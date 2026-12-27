use crate::{ALIGN, Entry, SECTOR, address::*, directory, encode::*, extent};
use std::collections::BTreeMap;

// Match the independent reader's resource limits. Reject unsupported layouts
// before copying even a single source byte to a potentially very large image.
const MAX_METADATA_BLOCKS: u64 = 128 * 1024 * 1024 / SECTOR as u64;
const MAX_PATH_BYTES: usize = 128 * 1024;
const MAX_ALL_PATH_BYTES: usize = 64 * 1024 * 1024;

fn validate_paths(lengths: impl Iterator<Item = usize>) -> Result<(), String> {
    let mut remaining = MAX_ALL_PATH_BYTES;
    for len in lengths {
        if len > MAX_PATH_BYTES {
            return Err("A relative disc path exceeds 128 KiB in UTF-8.".into());
        }
        remaining = remaining
            .checked_sub(len)
            .ok_or("Combined disc paths exceed 64 MiB in UTF-8.")?;
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct Node {
    pub path: String,
    pub name: Vec<u8>,
    pub parent: usize,
    pub children: Vec<usize>,
    pub is_dir: bool,
    pub size: u64,
    pub links: u16,
    pub unique: u32,
    pub icb: MetadataLbn,
    pub dir_data: MetadataLbn,
    pub file_data: PhysicalLbn,
}

impl Node {
    fn root() -> Self {
        Self {
            path: String::new(),
            name: vec![],
            parent: 0,
            children: vec![],
            is_dir: true,
            size: 0,
            links: 1,
            unique: 0,
            icb: MetadataLbn(1),
            dir_data: MetadataLbn(0),
            file_data: PhysicalLbn(0),
        }
    }
}

/// An immutable, complete placement plan. Table indexes are local to the plan.
#[derive(Debug)]
pub struct Layout {
    pub(crate) nodes: Vec<Node>,
    pub(crate) stamp: [u8; 12],
    pub(crate) label: [u8; 128],
    pub(crate) short: [u8; 32],
    pub(crate) volume_set: [u8; 128],
    pub(crate) meta_blocks: u32,
    pub(crate) mirror: PhysicalLbn,
    pub(crate) part_blocks: u32,
    pub(crate) last: Lba,
    pub(crate) dirs: u32,
}

impl Layout {
    pub fn size(&self) -> u64 {
        (self.last.0 as u64 + 1) * SECTOR as u64
    }
    pub(crate) fn reserve(&self) -> Lba {
        Lba(self.last.0 - 255)
    }
}

fn tree(entries: &[Entry]) -> Result<Vec<Node>, String> {
    let mut ordered = entries.iter().collect::<Vec<_>>();
    ordered.sort_unstable_by_key(|e| &e.path);
    let mut nodes = vec![Node::root()];
    let mut by_path = BTreeMap::from([("", 0_usize)]);
    for e in ordered {
        let (parent_path, name) = e.path.rsplit_once('/').unwrap_or(("", &e.path));
        if e.path.starts_with('/')
            || e.path.contains(['\\', ':'])
            || matches!(name, "" | "." | "..")
            || name.chars().any(is_invalid)
        {
            return Err(format!("Invalid UDF path: {}", e.path));
        }
        let encoded = cs0(name);
        if encoded.len() > 255 {
            return Err(format!(
                "UDF filename exceeds 255 encoded bytes: {}",
                e.path
            ));
        }
        let index = nodes.len();
        let parent = *by_path
            .get(parent_path)
            .ok_or_else(|| format!("Missing parent directory: {parent_path}"))?;
        if !nodes[parent].is_dir {
            return Err(format!("Not a directory: {parent_path}"));
        }
        if by_path.insert(e.path.as_str(), index).is_some() {
            return Err(format!("Duplicate UDF path: {}", e.path));
        }
        if e.is_dir {
            if e.size != 0 {
                return Err(format!("Directory has file data: {}", e.path));
            }
            nodes[parent].links = nodes[parent]
                .links
                .checked_add(1)
                .ok_or_else(|| format!("Too many directories in '{parent_path}'"))?;
        }
        nodes[parent].children.push(index);
        nodes.push(Node {
            path: e.path.clone(),
            name: encoded,
            parent,
            is_dir: e.is_dir,
            size: e.size,
            unique: narrow(index as u64 + 15)?,
            ..Node::root()
        });
    }
    Ok(nodes)
}

/// Freeze file order, determine all FID and AED sizes, then allocate partition
/// ranges monotonically. All arithmetic up to the final on-disk fields is u64.
pub fn plan(entries: &[Entry], label: &str) -> Result<Layout, String> {
    validate_label(label)?;
    // At least one block for each entry, plus FSD, root ICB and root data.
    if entries.len() > MAX_METADATA_BLOCKS as usize - 3 {
        return Err("Too many entries for the 128 MiB metadata limit.".into());
    }
    validate_paths(entries.iter().map(|e| e.path.len()))?;
    let mut nodes = tree(entries)?;
    let mut next = 1_u64; // FSD at metadata LBN 0
    let mut dirs = 0;
    for i in 0..nodes.len() {
        nodes[i].icb = MetadataLbn(narrow(next)?);
        next += 1;
        if nodes[i].is_dir {
            dirs += 1;
            let len = directory::size(&nodes, i);
            if len > extent::MAX {
                return Err(format!("Directory too large: {}", nodes[i].path));
            }
            nodes[i].size = len;
            nodes[i].dir_data = MetadataLbn(narrow(next)?);
            next += blocks(len);
        } else {
            narrow(blocks(nodes[i].size))?;
            next += extent::continuations(nodes[i].size);
        }
    }
    let meta = next.next_multiple_of(ALIGN as u64);
    if meta > MAX_METADATA_BLOCKS {
        return Err("The metadata partition exceeds 128 MiB.".into());
    }
    // Keep ordinary file data out of the two metadata allocations.
    next = ALIGN as u64 + meta;
    for node in &mut nodes {
        if !node.is_dir {
            if node.name_is_stream() {
                next = next.next_multiple_of(ALIGN as u64)
            }
            node.file_data = PhysicalLbn(narrow(next)?);
            next += blocks(node.size);
        }
    }
    let mirror = next.next_multiple_of(ALIGN as u64);
    let part = mirror + ALIGN as u64 + meta;
    // The reader stores the total sector count as u32, not just the last LBA.
    let last = narrow(PARTITION.0 as u64 + part + 288)? - 1;
    let t = now();
    let set = format!("{:08X}{:08X} BD2ISO", t.as_secs() as u32, t.subsec_nanos());
    Ok(Layout {
        nodes,
        stamp: timestamp(t)?,
        label: dstring(label),
        short: dstring(&short_label(label)),
        volume_set: dstring(&set),
        meta_blocks: narrow(meta)?,
        mirror: PhysicalLbn(narrow(mirror)?),
        part_blocks: narrow(part)?,
        last: Lba(last),
        dirs,
    })
}

impl Node {
    fn name_is_stream(&self) -> bool {
        self.path
            .rsplit_once('.')
            .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("m2ts"))
    }
}

#[cfg(test)]
mod limits {
    use super::*;
    #[test]
    fn budget_checks_do_not_need_huge_strings() {
        let at_limit = std::iter::repeat_n(MAX_PATH_BYTES, MAX_ALL_PATH_BYTES / MAX_PATH_BYTES);
        validate_paths(at_limit.clone()).unwrap();
        assert!(validate_paths(at_limit.chain([1])).is_err());
        assert!(validate_paths([MAX_PATH_BYTES + 1].into_iter()).is_err());
    }

    #[test]
    fn cumulative_directory_blocks_count_toward_metadata_limit() {
        // Two metadata blocks per empty directory, before the root stream.
        let entries: Vec<_> = (0..MAX_METADATA_BLOCKS / 2)
            .map(|i| Entry {
                path: format!("D{i:05}"),
                size: 0,
                is_dir: true,
            })
            .collect();
        let err = plan(&entries, "Disc").unwrap_err();
        assert!(err.contains("128 MiB"), "{err}");
    }
}
