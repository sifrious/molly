//! Molly's human gates (wave 1, R5).
//!
//! A run may start only when a person has locked its test, and that test failed for missing
//! behavior before any code was written (the RED baseline). A change may land only when a
//! person approved its files byte for byte. Both are decisions in one hash-chained log, and
//! **only a person's command writes a decision**: no run loop path, model reply, provider, MCP
//! tool or environment variable can create, change or backdate one.
//!
//! - [`gate`]: the read-only checks a run calls (`check_before_run`, `check_handoff`,
//!   `check_approval`, and `check_approval_record`, which also returns the approval it
//!   verified) and the exit 6 refusal document.
//! - [`log`]: the decisions log; reading verifies every line, `append` needs a [`Person`].
//! - [`person`]: who counts as a person, and how the command asks.
//! - [`commands`] and [`cli`]: `molly-gate lock-test`, `approve`, `decide`,
//!   `project-decision`, `check`, `approve-and-land`, `audit`, `show`. `approve-and-land`
//!   lands an approval: it builds the commit from the approved bytes and moves the branch the
//!   approval named, after a person confirms.
//! - [`red`], [`junit`], [`php_lexer`]: the RED baseline classifier, ported from
//!   `src/Actions/RecordRedBaseline.php`, and what feeds it.
//! - [`digest`], [`project`], [`choice`]: `DigestTaskFiles`, `RecordProjectDecision` and
//!   `NeedsYou\Decisions`, ported byte for byte (`resources/parity/gate`).
//!
//! Nothing outside this crate can make a [`Person`]:
//!
//! ```compile_fail
//! let person = molly_gate::Person::for_tests("agent");
//! ```
//!
//! ```compile_fail
//! let person = molly_gate::Person::confirm(Some("agent"), "approve", true);
//! ```
//!
//! and nothing outside it can append to the log, even with a person in hand:
//!
//! ```compile_fail
//! # fn f(home: &molly_gate::log::GateHome, person: &molly_gate::Person) {
//! molly_gate::log::append(home, person, "approval", serde_json::json!({}));
//! # }
//! ```
//!
//! These are API rules: they keep the run loop, a provider or molly-mcp from writing a
//! decision. They do not stop a process that runs as the same user and writes the files
//! itself. Which forgeries are refused, which are only detected, and which are neither is in
//! `docs/rust/wave1/decisions/r5.md`.

#[cfg(test)]
mod adversarial;
pub mod choice;
pub mod cli;
pub mod commands;
pub mod digest;
pub mod gate;
pub mod junit;
pub mod log;
pub mod person;
pub mod php_json;
pub mod php_lexer;
pub mod project;
pub mod red;
#[cfg(feature = "testing")]
pub mod testing;
pub mod time;
pub mod witness;
pub mod worktree;

pub use gate::{EXIT_GATE_REFUSED, Pass, Refusal, TaskFacts};
pub use person::Person;
