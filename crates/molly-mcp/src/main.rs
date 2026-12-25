//! `molly-mcp`: Molly's read-only three-graph engineering MCP server over stdio (MME-9854).
//!
//! `
//! molly-mcp [--store <path>] [--workspace <id>] [--account <id>] [--project <dir>] [--package-root <dir>] [--disclose-source]
//! `
//!
//! Serves only `molly_engineering_retrieve`, `molly_engineering_check` and
//! `molly_engineering_read_source`. Source text is withheld unless `--disclose-source`
//! (or `MOLLY_ENGINEERING_DISCLOSE_SOURCE=1`) opts in.

use std::process::ExitCode;

use molly_mcp::engineering::{DEFAULT_STORE, ServerConfig, TOOLS};
use molly_mcp::readonly::ReadToolsConfig;
use molly_mcp::stdio::serve;

const USAGE: &str = "Usage:
  molly-mcp [--store <path>] [--workspace <id>] [--account <id>] [--project <dir>] [--package-root <dir>] [--disclose-source]
            [--read-tools [--plans-db <path>] [--evidence <dir>]]
      Serve the read-only three-graph engineering tools over stdio MCP (newline-delimited JSON-RPC).
      --store             Knowledge store to read through a private copy (default .molly/knowledge.sqlite).
      --workspace         Bind the server to one workspace; other workspaces are refused with SCOPE_UNAUTHORIZED.
      --account           Bind the server to one account.
      --project           Application directory for seam guidance (packs and composer.lock). Without it, seam guidance is blocked.
                          With --read-tools it is also the Laravel project those tools read: composer.lock,
                          .molly/graphs and Git (default . for the read tools).
      --package-root      Molly checkout holding resources/seams (default: the checkout this binary was built from).
      --disclose-source   Opt in to returning source text (after secret redaction). Off by default.
      --read-tools        Also serve the read-only molly_knowledge, molly_plan (show) and molly_verify
                          (latest, check_evidence). Their writes are refused.
      --plans-db          The SQLite database with the molly_plans table, for molly_plan.
      --evidence          The directory molly_verify reads evidence from (default <project>/storage/molly/acceptance).
  molly-mcp tools --json    List the tools this server exposes.
  molly-mcp --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["--version"] => {
            println!("molly-mcp {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        ["--help" | "-h"] => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        ["tools", "--json"] => {
            println!(
                "{}",
                serde_json::json!({ "server": molly_mcp::stdio::SERVER_NAME, "tools": TOOLS, "read_only": true })
            );
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    let mut config = ServerConfig {
        disclose_source: std::env::var("MOLLY_ENGINEERING_DISCLOSE_SOURCE").is_ok_and(|v| v == "1"),
        ..ServerConfig::default()
    };
    let mut store_set = false;
    let mut package_root_set = false;
    let mut read_tools = false;
    let mut plans_db: Option<String> = None;
    let mut evidence: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index];
        if arg == "--disclose-source" {
            config.disclose_source = true;
            index += 1;
            continue;
        }
        if arg == "--read-tools" {
            if read_tools {
                eprintln!("{arg} was given more than once.\n\n{USAGE}");
                return ExitCode::from(2);
            }
            read_tools = true;
            index += 1;
            continue;
        }
        let value = args
            .get(index + 1)
            .copied()
            .filter(|v| !v.is_empty() && !v.starts_with("--"));
        let slot_taken;
        match arg {
            "--store" => {
                slot_taken = store_set;
                if let Some(value) = value {
                    config.store = value.into();
                    store_set = true;
                }
            }
            "--workspace" => {
                slot_taken = config.workspace.is_some();
                if let Some(value) = value {
                    config.workspace = Some(value.to_owned());
                }
            }
            "--account" => {
                slot_taken = config.account.is_some();
                if let Some(value) = value {
                    config.account = Some(value.to_owned());
                }
            }
            "--project" => {
                slot_taken = config.project.is_some();
                if let Some(value) = value {
                    config.project = Some(value.into());
                }
            }
            "--package-root" => {
                slot_taken = package_root_set;
                if let Some(value) = value {
                    config.package_root = value.into();
                    package_root_set = true;
                }
            }
            "--plans-db" => {
                slot_taken = plans_db.is_some();
                plans_db = value.map(str::to_owned).or(plans_db);
            }
            "--evidence" => {
                slot_taken = evidence.is_some();
                evidence = value.map(str::to_owned).or(evidence);
            }
            _ => {
                eprintln!("Unexpected argument {arg:?}.\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
        if slot_taken {
            eprintln!("{arg} was given more than once.\n\n{USAGE}");
            return ExitCode::from(2);
        }
        if value.is_none() {
            eprintln!("{arg} needs a non-empty value.\n\n{USAGE}");
            return ExitCode::from(2);
        }
        index += 2;
    }
    let _ = DEFAULT_STORE;
    if !read_tools && (plans_db.is_some() || evidence.is_some()) {
        eprintln!("--plans-db and --evidence only apply with --read-tools.\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if read_tools {
        let project = config
            .project
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let mut tools = ReadToolsConfig::new(project);
        tools.plans_db = plans_db.map(Into::into);
        if let Some(evidence) = evidence {
            tools.evidence_root = evidence.into();
        }
        config.read_tools = Some(tools);
    }

    match serve(&config) {
        Ok(code) => ExitCode::from(code as u8),
        Err(failure) => {
            eprintln!("molly-mcp stdio failed: {failure}");
            ExitCode::from(1)
        }
    }
}
