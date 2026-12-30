//! A gate home in a folder a test names, for the tests of other crates (feature `testing`).
//!
//! The public checks resolve the gate home of the running account themselves, so another crate
//! cannot point them at a log it prepared (R5 decision 19). A test of the run loop still has to
//! pass a hand-off through `check_handoff` and resolve a pin without touching `~/.molly`. This
//! module gives it a gate home in a temp folder, the same checks over it, and the two decisions
//! those tests start from, recorded as the person "Mary" of the crate's own tests.
//!
//! It exists only when the `testing` feature is on, which only `[dev-dependencies]` turn on. No
//! release build of `molly-gate`, `molly-core` or `molly-run` has it, and a test
//! (`testing_is_only_a_dev_dependency`) fails if a normal dependency turns it on.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::commands::{
    LockRequest, lock_output, prepare_choice, prepare_lock, prepare_mapping, prepare_pin, record,
};
use crate::gate::{Pass, Refusal, check_handoff_in, resolve_pin_in};
use crate::log::GateHome;
use crate::person::Person;

/// A gate home in a folder of the test's own.
pub struct TestGate {
    home: GateHome,
}

impl TestGate {
    /// The gate home at `dir`. The folder is made when the first decision is recorded.
    pub fn at(dir: impl Into<PathBuf>) -> TestGate {
        TestGate {
            home: GateHome::at(dir),
        }
    }

    pub fn dir(&self) -> &Path {
        self.home.dir()
    }

    /// Run the approval command against this test's gate home and return its outcome.
    pub fn approve_auto_lock(&self) -> crate::cli::Outcome {
        crate::cli::approve_auto_lock_for_tests(self.home.clone())
    }

    /// The decisions log, for a test that tampers with it.
    pub fn log_path(&self) -> PathBuf {
        self.home.log_path()
    }

    /// Lock `test` of the task in `task_file` after a RED run of `command` (its `{junit}` word is
    /// the report path), and give the hand-off `test_lock` object.
    ///
    /// # Errors
    ///
    /// The gate's refusal, as text.
    pub fn lock(
        &self,
        task_file: &Path,
        test: &str,
        command: Vec<String>,
    ) -> Result<Value, String> {
        let request = LockRequest {
            task_file: task_file.to_path_buf(),
            test: test.to_owned(),
            reason: "Locked by a test of another crate.".to_owned(),
            command,
            timeout: Duration::from_secs(60),
        };
        let prepared = prepare_lock(&self.home, &request).map_err(|error| error.to_string())?;
        let records = record(&self.home, &Person::for_tests("Mary"), prepared)
            .map_err(|error| error.to_string())?;
        records
            .first()
            .map(lock_output)
            .ok_or_else(|| "no lock was recorded".to_owned())
    }

    /// Record Mary's choice about `item`, through the same checks as `molly-gate decide`, and
    /// give its decision id.
    ///
    /// # Errors
    ///
    /// The gate's refusal, as text.
    pub fn choose(&self, item: &str, choice: &str) -> Result<String, String> {
        let prepared = prepare_choice(&self.home, &[item.to_owned()], choice, None)
            .map_err(|error| error.to_string())?;
        self.recorded(prepared)
    }

    /// Record Mary's pin of the task in `task_file` to `tier`, through the same checks as
    /// `molly-gate pin-tier`, and give its decision id.
    ///
    /// # Errors
    ///
    /// The gate's refusal, as text.
    pub fn pin(&self, task_file: &Path, tier: &str) -> Result<String, String> {
        let prepared =
            prepare_pin(&self.home, task_file, tier, None).map_err(|error| error.to_string())?;
        self.recorded(prepared)
    }

    /// Record Mary's confirmation of the task's mapping, as `molly-gate confirm-mapping`.
    ///
    /// # Errors
    ///
    /// The gate's refusal, as text.
    pub fn confirm_mapping(&self, task_file: &Path) -> Result<String, String> {
        let prepared = prepare_mapping(&self.home, task_file).map_err(|error| error.to_string())?;
        self.recorded(prepared)
    }

    fn recorded(&self, prepared: crate::commands::Prepared) -> Result<String, String> {
        record(&self.home, &Person::for_tests("Mary"), prepared)
            .map_err(|error| error.to_string())?
            .first()
            .map(|record| record.id.clone())
            .ok_or_else(|| "nothing was recorded".to_owned())
    }

    /// Record Mary's approval of `run_id`, bound to the run's `<evidence>/<run_id>/verdict.json`
    /// when an evidence root is given (as `molly-gate approve --verdict --evidence`), and give
    /// its decision id.
    ///
    /// # Errors
    ///
    /// The gate's refusal, as `CODE: message`.
    pub fn approve(
        &self,
        task_file: &Path,
        run_id: &str,
        evidence: Option<&Path>,
    ) -> Result<String, String> {
        let file = evidence.map(|evidence| evidence.join(run_id).join("verdict.json"));
        let verdict = evidence
            .zip(file.as_deref())
            .map(|(evidence, file)| crate::commands::VerdictAt { evidence, file });
        let prepared = crate::commands::prepare_approval(&self.home, task_file, run_id, verdict)
            .map_err(|error| error.to_string())?;
        let records = record(&self.home, &Person::for_tests("Mary"), prepared)
            .map_err(|error| error.to_string())?;
        records
            .first()
            .map(|record| record.id.clone())
            .ok_or_else(|| "no approval was recorded".to_owned())
    }

    /// [`crate::gate::check_handoff`] over this gate home.
    ///
    /// # Errors
    ///
    /// The refusal the real check gives.
    pub fn check_handoff(&self, handoff: &Value, task_file: &Path) -> Result<Pass, Refusal> {
        check_handoff_in(&self.home, handoff, task_file)
    }

    /// [`crate::gate::resolve_pin`] over this gate home.
    ///
    /// # Errors
    ///
    /// Why the pin is not a person's decision.
    pub fn resolve_pin(&self, pin: &Value, repo: &Path, task_id: &str) -> Result<String, String> {
        resolve_pin_in(&self.home, pin, repo, task_id)
    }
}
