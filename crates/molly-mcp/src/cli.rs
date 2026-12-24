//! `molly-core mcp`: command-line options for the Molly MCP server.

use std::path::{Path, PathBuf};

use crate::server::{MollyConfig, serve};

pub const USAGE: &str = "  molly-core mcp [--workspace <dir>] [--package-root <dir>] [--database <sqlite>]
                 [--knowledge <sqlite>] [--tuitor-packs <dir>]
                                                   Serve the read-only Molly MCP tools over stdio (newline-delimited
                                                   JSON-RPC), the same listing as php artisan mcp:start molly.
                                                   molly_plan, molly_task and molly_verify stay on the PHP server.
                                                   --workspace     The Laravel application (default: current directory).
                                                   --package-root  The Molly checkout that holds resources/ (default: the
                                                                   checkout this binary was built from).
                                                   --database      The application's SQLite database for tasks and seam
                                                                   revisions (default: DB_DATABASE, then
                                                                   <workspace>/database/database.sqlite when it exists).
                                                   --knowledge     Knowledge graph database (default:
                                                                   MOLLY_KNOWLEDGE_DATABASE, then
                                                                   <workspace>/.molly/knowledge.sqlite).
                                                   --tuitor-packs  Tuitor's packs folder (default: MOLLY_TUITOR_PACKS, then
                                                                   $TUITOR_HOME/packs or ~/.tuitor/packs).";

fn absolute(base: &Path, path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

/// Builds the server configuration from the arguments after `mcp` and the environment.
pub fn config_from(
    args: &[&str],
    env: impl Fn(&str) -> Option<String>,
) -> Result<MollyConfig, String> {
    let mut workspace: Option<String> = None;
    let mut package_root: Option<String> = None;
    let mut database: Option<String> = None;
    let mut knowledge: Option<String> = None;
    let mut tuitor: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let slot = match args[index] {
            "--workspace" => &mut workspace,
            "--package-root" => &mut package_root,
            "--database" => &mut database,
            "--knowledge" => &mut knowledge,
            "--tuitor-packs" => &mut tuitor,
            other => return Err(format!("Unexpected argument {other:?} for molly-core mcp.")),
        };
        let Some(value) = args
            .get(index + 1)
            .filter(|value| !value.is_empty() && !value.starts_with("--"))
        else {
            return Err(format!("{} needs a non-empty value.", args[index]));
        };
        if slot.replace((*value).to_owned()).is_some() {
            return Err(format!("{} was given more than once.", args[index]));
        }
        index += 2;
    }

    let cwd = std::env::current_dir()
        .map_err(|error| format!("Molly could not read the current directory: {error}"))?;
    let workspace = absolute(&cwd, &workspace.unwrap_or_else(|| ".".to_owned()));
    let workspace = workspace.canonicalize().unwrap_or(workspace);
    let package_root = package_root
        .map(|root| absolute(&cwd, &root))
        .unwrap_or_else(MollyConfig::default_package_root);
    let database = database
        .map(|path| absolute(&cwd, &path))
        .or_else(|| {
            env("DB_DATABASE")
                .filter(|path| !path.is_empty() && path != ":memory:")
                .map(|path| absolute(&workspace, &path))
        })
        .or_else(|| {
            let fallback = workspace.join("database/database.sqlite");
            fallback.is_file().then_some(fallback)
        });
    let knowledge = knowledge
        .or_else(|| env("MOLLY_KNOWLEDGE_DATABASE").filter(|path| !path.trim().is_empty()))
        .map_or_else(
            || workspace.join(".molly/knowledge.sqlite"),
            |path| absolute(&workspace, &path),
        );
    let tuitor_packs = tuitor
        .map(|path| absolute(&cwd, &path))
        .or_else(|| {
            env("MOLLY_TUITOR_PACKS")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| {
            let home = env("TUITOR_HOME")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    env("HOME")
                        .map(|home| PathBuf::from(home.trim_end_matches('/')).join(".tuitor"))
                })?;
            Some(home.join("packs"))
        });
    Ok(MollyConfig {
        workspace,
        package_root,
        database,
        knowledge,
        tuitor_packs,
    })
}

/// Runs `molly-core mcp`. Returns the exit code, or a usage message.
pub fn run(args: &[&str]) -> Result<i32, String> {
    let config = config_from(args, |name| std::env::var(name).ok())?;
    serve(&config).map_err(|error| format!("molly-core mcp stdio failed: {error}"))
}
