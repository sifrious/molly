//! Molly ticket attempts as laravel-rust durable workflows (MME-10180).
//!
//! One `molly.ticket` run per ticket attempt. The run waits on an inbox that the
//! runners feed through the `workflow:*` commands: each of Molly's 12 steps is
//! recorded as a workflow step, and the attempt's end completes or fails the run.
//! the workflow dashboard reads the resulting workflow and queue tables.

pub mod console;
pub mod workflows;

laravel::db::migrations!(fn migrations = "database/migrations");

/// The SQLite file that holds the workflow, queue and attempt tables.
///
/// `MOLLY_WORKFLOW_DB` names it; the default is
/// `~/.molly/private/workflows/workflows.sqlite`. The shell's `DB_*` variables
/// are deliberately ignored, so the workflow database is always this file.
pub fn database_path() -> String {
    std::env::var("MOLLY_WORKFLOW_DB").unwrap_or_else(|_| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        format!("{home}/.molly/private/workflows/workflows.sqlite")
    })
}

/// The settings that point the app at the database path.
pub fn settings() -> Vec<(String, String)> {
    let path = database_path();
    if let Some(dir) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    [
        ("DB_CONNECTION", "sqlite".to_string()),
        (
            "DATABASE_URL",
            format!("sqlite://{path}?mode=rwc&journal_mode=wal&busy_timeout=5000"),
        ),
        ("QUEUE_CONNECTION", "database".to_string()),
        ("WORKFLOW_STORE", "database".to_string()),
        ("APP_ENV", "local".to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// Build the application.
pub fn configure() -> laravel::foundation::ApplicationBuilder {
    laravel::Application::configure()
        .with_envs(settings())
        .with_migrations(migrations())
        .with_commands(|commands, _config| {
            commands
                .add::<console::Start>()
                .add::<console::Step>()
                .add::<console::Complete>()
                .add::<console::Attempt>()
                .add::<console::Work>();
        })
}
