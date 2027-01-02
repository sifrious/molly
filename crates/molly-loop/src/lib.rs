//! The records of Molly's loop, and the program that decides which step runs next.
//!
//! An incoming [`change::ChangeRecord`] keeps the original signal word for word. The steps
//! in [`step::Step`] hand records to each other, as the versioned documents of [`handoff`].
//! Nothing here calls a model, opens a file or reads a clock: the caller passes everything
//! in, so the same input always gives the same answer.

pub mod absence_search;
pub mod actor;
pub mod actors;
pub mod change;
pub mod chunk;
pub mod claim;
pub mod command;
pub mod digest;
pub mod entry;
pub mod expectations;
pub mod facilitator;
pub mod gaps;
pub mod handoff;
pub mod insight;
pub mod manifest;
pub mod plan_review;
pub mod repeat;
pub mod run;
pub mod search;
pub mod step;
pub mod steps;
pub mod triage;
pub mod triage_form;
pub mod watch;
