//! Local coordinator: parsing, serialized event acceptance and command output.
mod core;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod private_review;

use core::{Outcome, Request, Result, step};
use rusqlite::{Connection, TransactionBehavior};
use std::io::{Read, stdin};

fn apply(
    connection: &mut Connection,
    request: &Request,
    guard: impl Fn(&Connection) -> Result<()>,
) -> Result<Outcome> {
    guard(connection)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut tasks = Vec::new();
    {
        let mut statement = tx.prepare("SELECT request FROM pipeline_accepted ORDER BY seq")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            let accepted: Request = serde_json::from_str(&row?)?;
            let (state, replay) = step(tasks, &accepted)?;
            if !replay.changed {
                return Err("accepted pipeline history cannot be replayed".into());
            }
            tasks = state;
        }
    }
    let (_, outcome) = step(tasks, request)?;
    if outcome.changed {
        tx.execute(
            "INSERT INTO pipeline_accepted(request) VALUES (?1)",
            [serde_json::to_string(request)?],
        )?;
    }
    guard(&tx)?;
    tx.commit()?;
    Ok(outcome)
}

fn open(database: &str) -> Result<Connection> {
    let conn = Connection::open(database)?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS pipeline_accepted (seq INTEGER PRIMARY KEY, request TEXT NOT NULL);"
    )?;
    Ok(conn)
}

/// Consumes exactly one typed command from stdin; returns after committing.
pub fn run(database: &str) -> std::result::Result<(String, u8), String> {
    (|| -> Result<(String, u8)> {
        let mut body = Vec::new();
        stdin().take(65_537).read_to_end(&mut body)?;
        if body.len() > 65_536 {
            return Err("pipeline request too large".into());
        }
        let request: Request = serde_json::from_slice(&body)?;
        if request.is_private_review_hold() {
            return Err("private review hold is not admitted through pipeline stdin".into());
        }
        if request.is_private_review_send_back() {
            return Err("private review send-back is not admitted through pipeline stdin".into());
        }
        let outcome = apply(&mut open(database)?, &request, |_| Ok(()))?;
        Ok((format!("{}\n", serde_json::to_string(&outcome)?), 0))
    })()
    .map_err(|e| e.to_string())
}

/// Record a rejection only. This command cannot release or retry the held candidate.
pub fn review_hold(root: &str) -> std::result::Result<(String, u8), String> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        private_review::run(root).map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = root;
        Err("private review hold is not supported on this platform".to_owned())
    }
}

/// Send the exact held candidate back for one fresh attempt with reviewer notes.
/// The hold event and its receipt stay as recorded.
pub fn run_private_review_send_back(root: &str) -> std::result::Result<(String, u8), String> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        private_review::run_send_back(root).map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = root;
        Err("private review send-back is not supported on this platform".to_owned())
    }
}
