#![deny(unsafe_op_in_unsafe_fn)]
mod create;
mod digest;
mod pipeline;
mod platform;
mod preflight;
mod verify;
pub use create::{Operation, Outcome, Pending, Request, run};
pub use preflight::layout;

pub struct Progress<'a> {
    pub phase: &'static str,
    pub path: &'a str,
    pub done: u64,
    pub total: u64,
}
impl<'a> Progress<'a> {
    pub(crate) fn new(phase: &'static str, path: &'a str, done: u64, total: u64) -> Self {
        Self {
            phase,
            path,
            done,
            total,
        }
    }
}
pub fn source_bytes(disc: &disc::Disc) -> u64 {
    disc.entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .map(|e| e.size)
        .sum()
}
