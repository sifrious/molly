//! The Bloom task contract, ported from `src/Contracts` (MME-9515).
//!
//! [`task_contract::TaskContract`] reads, checks and writes `molly.task_contract.v1` documents
//! byte for byte as the PHP classes do. Errors are the PHP exception messages. The crate
//! depends only on `serde_json` and `molly-phpjson`: Bloom reads the JSON, not these types.

pub mod acceptance_test;
pub mod approval_requirements;
pub mod display_status;
pub mod execution_target;
pub mod json_codec;
pub mod json_ids;
pub mod json_lists;
pub mod json_scalars;
pub mod repository_identity;
pub mod task_contract;
pub mod verifier_policy_map;
