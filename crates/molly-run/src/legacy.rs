//! Runs written before the journal was the only record.
//!
//! An old run directory also holds `run.json`, `receipts/` and `checkpoints.jsonl`. This
//! is the only module that knows about them, and it only reads. `checkpoints.jsonl` was
//! the one place that recorded the start of a run, its frozen base and its timeline, so
//! those come from there. Everything else comes from the journal: when `run.json` says
//! something else about how a run ended, the journal is right.
