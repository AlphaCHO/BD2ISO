//! Sequential I/O with at most one block of read-ahead. The writer and its
//! observer stay on the caller's thread. Only the input reader moves.
use std::{
    io::{self, Read, Write},
    sync::mpsc::sync_channel,
    thread,
};

const MIB: u64 = 1 << 20;
const PIPELINE_MIN: u64 = 8 * MIB;

/// Keep the chunk boundaries deterministic for the subsequent ISO readback.
pub(crate) fn block_size(size: u64) -> usize {
    if size < MIB {
        256 << 10
    } else if size < 32 * MIB {
        1 << 20
    } else if size < 1024 * MIB {
        4 << 20
    } else {
        8 << 20
    }
}

/// One instance per job. A smaller file reuses the prefix of a previous
/// allocation. The maximum retained payload is two 8 MiB blocks.
pub(crate) struct Copier {
    first: Vec<u8>,
    second: Vec<u8>,
}

fn buffer(storage: &mut Vec<u8>, len: usize) -> &mut [u8] {
    if storage.len() < len {
        storage.resize(len, 0);
    }
    &mut storage[..len]
}

impl Copier {
    pub(crate) fn new() -> Self {
        Self {
            first: Vec::new(),
            second: Vec::new(),
        }
    }

    pub(crate) fn copy<R: Read + Send, W: Write>(
        &mut self,
        mut source: R,
        out: &mut W,
        size: u64,
        mut observe: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if size == 0 {
            return Ok(());
        }
        let block = block_size(size);
        let first = buffer(&mut self.first, block);
        let mut write = |data: &[u8]| {
            observe(data)?;
            out.write_all(data)
        };
        if size < PIPELINE_MIN {
            let mut left = size;
            while left != 0 {
                let n = left.min(block as u64) as usize;
                source.read_exact(&mut first[..n])?;
                write(&first[..n])?;
                left -= n as u64;
            }
            return Ok(());
        }

        let second = buffer(&mut self.second, block);
        thread::scope(|scope| {
            // Transfer unique borrows through the queues. No block is copied or
            // reused while the consumer is still hashing or writing its bytes.
            let (recycle, free) = sync_channel(2);
            let (filled, ready) = sync_channel(1);
            let reader = thread::Builder::new()
                .name("bd2iso-read".into())
                .spawn_scoped(scope, move || -> io::Result<()> {
                    let mut left = size;
                    for buf in [first, second].into_iter().chain(free) {
                        let n = left.min(block as u64) as usize;
                        source.read_exact(&mut buf[..n])?;
                        if filled.send(&mut buf[..n]).is_err() {
                            break; // The writer stopped or was cancelled.
                        }
                        left -= n as u64;
                        if left == 0 {
                            break;
                        }
                    }
                    Ok(())
                })?;

            // Drop both consumer endpoints before joining on *every* exit.
            // Otherwise a failed write could leave the reader waiting forever.
            let written = (move || -> io::Result<()> {
                for buf in ready {
                    write(buf)?;
                    // A disconnected free queue is normal after the last read.
                    let _ = recycle.send(buf);
                }
                Ok(())
            })();
            let read = reader
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("The input reader panicked.")));
            written.and(read)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn predictable_boundaries_and_empty_input() {
        for (boundary, lower, upper) in [
            (MIB, 256 << 10, 1 << 20),
            (32 * MIB, 1 << 20, 4 << 20),
            (1024 * MIB, 4 << 20, 8 << 20),
        ] {
            assert_eq!(block_size(boundary - 1), lower);
            assert_eq!(block_size(boundary), upper);
        }
        assert_eq!(block_size(u64::MAX), 8 << 20);
        let mut copier = Copier::new();
        copier
            .copy(io::empty(), &mut io::sink(), 0, |_| unreachable!())
            .unwrap();
        assert!(copier.first.is_empty() && copier.second.is_empty());
    }

    #[test]
    fn exact_order_on_caller_thread_and_reuses_buffers() {
        let mut copier = Copier::new();
        let length = PIPELINE_MIN as usize + 37;
        let mut input = vec![0; length + 23];
        for (i, chunk) in input.chunks_mut(MIB as usize).enumerate() {
            chunk.fill(i as u8);
        }
        let written = Rc::new(Cell::new(0));
        let mut out = Vec::new();
        let caller = thread::current().id();
        copier
            .copy(&input[..], &mut out, length as u64, |data| {
                assert_eq!(thread::current().id(), caller);
                let at = written.get();
                assert_eq!(data.len(), (length - at).min(MIB as usize));
                assert_eq!(data, &input[at..at + data.len()]);
                written.set(at + data.len());
                Ok(())
            })
            .unwrap();
        assert_eq!(out, input[..length]);
        assert_eq!(written.get(), length);
        let memory = (copier.first.as_ptr(), copier.second.as_ptr());
        out.clear();
        copier.copy(&b"abc"[..], &mut out, 3, |_| Ok(())).unwrap();
        assert_eq!(out, b"abc");
        assert_eq!(memory, (copier.first.as_ptr(), copier.second.as_ptr()));
    }

    #[test]
    fn early_consumer_exit_drops_read_ahead_and_preserves_error() {
        let mut copier = Copier::new();
        let mut out = Vec::new();
        let mut count = 0;
        let err = copier
            .copy(io::repeat(1), &mut out, PIPELINE_MIN, |_| {
                count += 1;
                if count == 3 {
                    return Err(io::Error::other("cancelled"));
                }
                Ok(())
            })
            .unwrap_err();
        assert_eq!(err.to_string(), "cancelled");
        assert_eq!(out.len(), 2 * MIB as usize);
        let mut short = [0_u8; 32];
        let err = copier
            .copy(io::repeat(9), &mut &mut short[..], PIPELINE_MIN, |_| Ok(()))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::WriteZero);
        assert_eq!(short, [9; 32]);
    }

    #[test]
    fn second_read_can_run_before_first_write_and_a_reader_panic_is_an_error() {
        use std::{sync::mpsc::SyncSender, time::Duration};
        struct Probe {
            signal: SyncSender<()>,
            reads: usize,
        }
        impl Read for Probe {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.reads += 1;
                if self.reads == 2 {
                    self.signal.send(()).unwrap();
                    panic!("simulated worker failure");
                }
                buf.fill(1);
                Ok(buf.len())
            }
        }
        let (signal, next_read) = sync_channel(1);
        let mut out = Vec::new();
        let reader = Probe { signal, reads: 0 };
        let err = Copier::new()
            .copy(reader, &mut out, PIPELINE_MIN, |_| {
                next_read
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)
            })
            .unwrap_err();
        assert_eq!(err.to_string(), "The input reader panicked.");
        assert_eq!(out.len(), MIB as usize);
    }

    #[test]
    fn truncation_never_writes_a_partial_chunk() {
        let mut copier = Copier::new();
        for size in [2 * MIB, PIPELINE_MIN] {
            let mut observed = 0;
            let err = copier
                .copy(io::repeat(2).take(MIB + 1), &mut io::sink(), size, |buf| {
                    observed += buf.len();
                    Ok(())
                })
                .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
            assert_eq!(observed as u64, MIB);
        }
    }
}
