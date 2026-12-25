//! A session's output, capped at a fixed number of bytes. The newest bytes are kept; the oldest
//! are dropped and counted.

use std::collections::VecDeque;

use serde::Serialize;

pub const DEFAULT_CAPACITY: usize = 64 * 1024;
pub const MIN_CAPACITY: usize = 256;
pub const MAX_CAPACITY: usize = 16 * 1024 * 1024;

pub struct Scrollback {
    bytes: VecDeque<u8>,
    capacity: usize,
    total: u64,
}

/// The counts `workspace status` and `workspace attach` report. `retained_bytes` never exceeds
/// `capacity_bytes`, and `retained_bytes + dropped_bytes == total_bytes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ScrollbackStats {
    pub capacity_bytes: usize,
    pub retained_bytes: usize,
    pub dropped_bytes: u64,
    pub total_bytes: u64,
}

impl Scrollback {
    /// `capacity` is clamped into `MIN_CAPACITY..=MAX_CAPACITY`. The command line rejects a value
    /// outside that range before it gets here.
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.clamp(MIN_CAPACITY, MAX_CAPACITY);
        Self {
            bytes: VecDeque::with_capacity(capacity.min(DEFAULT_CAPACITY)),
            capacity,
            total: 0,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.total += chunk.len() as u64;
        let kept = &chunk[chunk.len().saturating_sub(self.capacity)..];
        let overflow = (self.bytes.len() + kept.len()).saturating_sub(self.capacity);
        self.bytes.drain(..overflow);
        self.bytes.extend(kept);
    }

    pub fn stats(&self) -> ScrollbackStats {
        ScrollbackStats {
            capacity_bytes: self.capacity,
            retained_bytes: self.bytes.len(),
            dropped_bytes: self.total - self.bytes.len() as u64,
            total_bytes: self.total,
        }
    }

    /// The offset, counted from the session's first byte, of the next byte to arrive.
    pub fn end(&self) -> u64 {
        self.total
    }

    /// The retained bytes. Once bytes have been dropped, the first line is cut short, so it is
    /// left out up to its newline: a secret split by the cut would not be recognized by the
    /// redactor.
    pub fn snapshot(&self) -> Vec<u8> {
        let (front, back) = self.bytes.as_slices();
        let mut bytes = [front, back].concat();
        if self.total > bytes.len() as u64 {
            if let Some(newline) = bytes.iter().position(|&byte| byte == b'\n') {
                bytes.drain(..=newline);
            }
        }
        bytes
    }

    /// The bytes from offset `from` to the end, and how many bytes after `from` were dropped
    /// before they could be read.
    pub fn since(&self, from: u64) -> (Vec<u8>, u64) {
        let first_retained = self.total - self.bytes.len() as u64;
        let skipped = first_retained.saturating_sub(from);
        let start = usize::try_from(from.max(first_retained) - first_retained).unwrap_or(0);
        (self.bytes.range(start..).copied().collect(), skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_bytes_within_the_capacity() {
        let mut scrollback = Scrollback::new(MIN_CAPACITY);
        for line in 0..100 {
            scrollback.push(format!("line-{line:05}\n").as_bytes());
        }
        let stats = scrollback.stats();

        assert_eq!(stats.capacity_bytes, 256);
        assert_eq!(stats.retained_bytes, 256);
        assert_eq!(stats.total_bytes, 1100);
        assert_eq!(stats.dropped_bytes, 1100 - 256);
        let text = String::from_utf8(scrollback.snapshot()).unwrap();
        assert!(text.ends_with("line-00099\n"));
        assert!(text.starts_with("line-"), "the cut first line is left out");
    }

    #[test]
    fn a_chunk_larger_than_the_capacity_keeps_its_tail() {
        let mut scrollback = Scrollback::new(MIN_CAPACITY);
        scrollback.push(&[b'a'; 1000]);
        scrollback.push(b"\nend");

        assert_eq!(scrollback.stats().retained_bytes, 256);
        assert_eq!(scrollback.snapshot(), b"end");
    }

    #[test]
    fn since_reports_what_was_dropped_before_it_was_read() {
        let mut scrollback = Scrollback::new(MIN_CAPACITY);
        scrollback.push(&[b'x'; 300]);

        let (bytes, skipped) = scrollback.since(0);
        assert_eq!((bytes.len(), skipped), (256, 44));
        let (bytes, skipped) = scrollback.since(290);
        assert_eq!((bytes.len(), skipped), (10, 0));
        assert_eq!(scrollback.since(scrollback.end()).0.len(), 0);
    }
}
