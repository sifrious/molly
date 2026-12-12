//! The journal of a run: `journal.jsonl`, the only record of what the run did.
//!
//! - It is append-only. Every line is fsynced before the step after it begins, and every
//!   line names the digest of the line before it (see [`crate::entry`]).
//! - A process appends only while it holds the run's lease. Every append checks that
//!   again under the lease lock, so a process that lost the run cannot write to it.
//! - A last line without a newline is a write that a crash cut off. The next process
//!   discards it and says so. Any other damage is `journal_corrupt`: the run stops and
//!   the file is left as it is.
