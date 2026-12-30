use std::time::Duration;

/// Hold the optional cross-process model slot until the response has been read.
/// The slot is a separate SQLite file: it never locks task or evidence writes.
/// Dropping the connection (including on process exit) releases the transaction.
///
/// # Errors
///
/// The configured slot cannot be opened or acquired within one hour.
pub fn local_model_slot() -> rusqlite::Result<Option<rusqlite::Connection>> {
    let Some(path) = std::env::var_os("MOLLY_LOCAL_MODEL_SLOT") else {
        return Ok(None);
    };
    let slot = rusqlite::Connection::open(path)?;
    slot.busy_timeout(Duration::from_secs(3600))?;
    slot.execute_batch("BEGIN IMMEDIATE")?;
    Ok(Some(slot))
}
