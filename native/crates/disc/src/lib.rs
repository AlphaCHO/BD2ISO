//! Read-only Blu-ray source inventory and naming. Never touches the destination.
#![forbid(unsafe_code)]

mod bdmt;
mod naming;
mod scan;
mod tree;

pub use naming::{suggest_filename, validate_filename};
pub use scan::scan;
pub use tree::{Disc, Entry, Title};
