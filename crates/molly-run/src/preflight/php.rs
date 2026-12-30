//! The checks of the preflight for a PHP project: its packages, its built assets and its database.
//! A run asks them only when a command runs a program from `vendor/bin/`.
//!
//! The verifier works in a checkout of the frozen commit. Only `vendor/` comes from elsewhere, from
//! the copy of the run, which has no links. So a file that Git ignores, such as
//! `public/build/manifest.json`, is not there, and these checks read the files of the base.

use std::collections::BTreeMap;
use std::net::{TcpStream, ToSocketAddrs as _};
use std::path::Path;
use std::time::Duration;

use molly_verify::{LeftOut, left_out_message, left_out_packages};

use super::{Check, Code, output_of};
use crate::Task;
use crate::packages::{compare, compare_copy};

/// The packages: `vendor/` matches `composer.lock`, and no package that the tests load stays out
/// of the copy (MME-9774).
///
/// For a task with a commit, `vendor/` comes from the folder `fixture`, and its list has to name
/// the packages of the lock of the commit. Otherwise the copy `trusted` has the packages of the
/// folder, and its list has to name those of its own lock.
///
/// A package of a `path` repository is a link in `vendor/`, and every copy leaves links out. The
/// run refuses such a package when the tests load it, with and without a commit, and names the
/// command that copies it. [`left_out_packages`] says which places it reads to decide that. A
/// package that nothing loads gives a warning, and the run goes on.
pub(crate) fn vendor(
    task: &Task,
    fixture: &Path,
    trusted: &Path,
    from_folder: bool,
    program: &str,
) -> Check {
    let mut check = Check::new("vendor");
    let said = |text: String| {
        format!(
            "repo {}: verification runs {program}, and {text}",
            task.repo
        )
    };
    let compared = if from_folder {
        compare(fixture, trusted).map(Some)
    } else {
        compare_copy(trusted)
    };
    match compared {
        Ok(Some(count)) => check.note(format!(
            "vendor/composer/installed.json names the {count} packages that composer.lock names"
        )),
        Ok(None) => check.warn(
            Code::ComposerLockMissing,
            said("repo has no composer.lock, so nobody compared vendor/ with it.".to_owned()),
        ),
        Err((code, text)) => {
            check.fail(code, said(text));
            return check;
        }
    }
    let packages = left_out_packages(&fixture.join("vendor"), &trusted.join("vendor"));
    let needed: Vec<&LeftOut> = packages.iter().filter(|package| package.needed()).collect();
    let (linked, absent): (Vec<&LeftOut>, Vec<&LeftOut>) =
        needed.into_iter().partition(|package| package.linked);
    if !linked.is_empty() {
        check.fail(Code::LinkedPackageMissing, said(left_out_message(&linked)));
    }
    if !absent.is_empty() {
        check.fail(Code::VendorUnavailable, said(left_out_message(&absent)));
    }
    let unneeded: Vec<&LeftOut> = packages
        .iter()
        .filter(|package| !package.needed())
        .collect();
    if !unneeded.is_empty() {
        check.warn(
            Code::LinkedPackageLeftOut,
            said(left_out_message(&unneeded)),
        );
    }
    check
}

/// The names that Vite reads its settings from.
const VITE_CONFIGS: [&str; 6] = [
    "vite.config.js",
    "vite.config.ts",
    "vite.config.mjs",
    "vite.config.cjs",
    "vite.config.mts",
    "vite.config.cts",
];

/// Where Laravel looks for the built assets, and the file of `npm run dev`.
const BUILT: [&str; 3] = [
    "public/build/manifest.json",
    "public/build/.vite/manifest.json",
    "public/hot",
];

/// The built assets of Vite, when the views of the base need them in a test.
///
/// The rule: the base declares Vite (a `vite.config.*`, or `vite` in `package.json`), a Blade view
/// below `resources/views/` calls `@vite(`, the base has no `public/build/manifest.json` and no
/// `public/hot`, and no PHP file below `tests/` calls `withoutVite`. Then a test that renders such
/// a view fails with `ViteManifestNotFoundException`, whatever the candidate does. A project
/// without Vite skips the check.
pub(crate) fn vite(trusted: &Path, base: &[String]) -> Check {
    let declared = base
        .iter()
        .any(|file| VITE_CONFIGS.contains(&file.as_str()))
        || (base.iter().any(|file| file == "package.json")
            && declares_vite(&read(trusted, "package.json")));
    if !declared {
        return Check::skipped(
            "vite",
            "the base has no vite.config and no vite in package.json",
        );
    }
    let mut check = Check::new("vite");
    let view = base.iter().find(|file| {
        file.starts_with("resources/views/")
            && file.ends_with(".blade.php")
            && read(trusted, file).contains("@vite(")
    });
    let Some(view) = view else {
        check.note("no Blade view of the base calls @vite".to_owned());
        return check;
    };
    let built = BUILT
        .into_iter()
        .find(|file| base.iter().any(|known| known.as_str() == *file));
    if let Some(built) = built {
        check.note(format!("the base has {built}"));
        return check;
    }
    let without = base.iter().find(|file| {
        file.starts_with("tests/")
            && file.ends_with(".php")
            && read(trusted, file).contains("withoutVite")
    });
    if let Some(file) = without {
        check.note(format!("{file} calls withoutVite"));
        return check;
    }
    check.fail(
        Code::MissingViteAssets,
        format!(
            "{view} calls @vite, and the frozen base has no public/build/manifest.json and no public/hot. The verifier works in a checkout of the commit, without the files that Git ignores, so a test that renders this view fails with ViteManifestNotFoundException. Call $this->withoutVite() in setUp() of tests/TestCase.php, or commit the built assets."
        ),
    );
    check
}

/// Whether a `package.json` names `vite` among its dependencies.
fn declares_vite(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    ["dependencies", "devDependencies"]
        .iter()
        .any(|list| value[*list].get("vite").is_some())
}

/// A database setting of the tests, and the file that makes it.
type Settings = BTreeMap<String, (String, &'static str)>;

/// The database of the tests is a disposable one on this machine, and the tests can reach it.
///
/// The commands get a cleared environment and no `.env`, so the tests take their settings from
/// `phpunit.xml` (or `phpunit.xml.dist` without it) of the base, then from a committed
/// `.env.testing`, then from `config/database.php`. The rule:
///
/// * Settings with a host that is not `127.0.0.1`, `::1` or `localhost`, in `DB_HOST` or in
///   `DB_URL`, fail with `database_unsafe`. Such a host is shared, perhaps a production one.
/// * SQLite with `:memory:` passes. Another SQLite file has to be in the base, else the tests
///   cannot open it: `database_unavailable`.
/// * PostgreSQL, MySQL, MariaDB and SQL Server need a connection. The sandbox of macOS denies
///   every one, also to `127.0.0.1`, so they fail with `database_unavailable` there. Without the
///   sandbox the port on this machine has to answer.
/// * Without a database setting, and without `DB_DATABASE` for SQLite, the check is skipped:
///   `config/database.php` decides, and nobody reads it here.
pub(crate) fn database(trusted: &Path, base: &[String], contained: bool) -> Check {
    let settings = settings(trusted, base);
    let value = |name: &str| settings.get(name).map(|(value, _)| value.as_str());
    let Some(source) = settings.values().next().map(|(_, source)| *source) else {
        return Check::skipped(
            "database",
            "phpunit.xml and .env.testing of the base set no database, and the commands get a cleared environment without .env",
        );
    };
    let address = value("DB_URL").and_then(|text| url::Url::parse(text).ok());
    let host = value("DB_HOST").map(str::to_owned).or_else(|| {
        address
            .as_ref()
            .and_then(|address| address.host_str().map(str::to_owned))
    });
    let connection = value("DB_CONNECTION")
        .map(str::to_owned)
        .or_else(|| address.as_ref().map(|address| address.scheme().to_owned()));
    // The file that sets a value, for the sentences.
    let from = |name: &str| settings.get(name).map_or(source, |(_, file)| *file);
    let mut check = Check::new("database");
    if host.as_deref().is_some_and(|host| !is_loopback(host)) {
        let source = if settings.contains_key("DB_HOST") {
            from("DB_HOST")
        } else {
            from("DB_URL")
        };
        check.fail(
            Code::DatabaseUnsafe,
            format!(
                "{source} sets the database of the tests to a host that is not this machine. The tests of a run use a disposable database on this machine, never a shared or production one. Set DB_CONNECTION=sqlite and DB_DATABASE=:memory: in phpunit.xml."
            ),
        );
        return check;
    }
    let source = if settings.contains_key("DB_CONNECTION") {
        from("DB_CONNECTION")
    } else {
        from("DB_URL")
    };
    match connection.as_deref() {
        Some("sqlite") => match value("DB_DATABASE") {
            Some(":memory:") => check.note("SQLite in memory".to_owned()),
            Some(file) if base.iter().any(|known| known == file) => {
                check.note(format!("SQLite in {file} of the base"));
            }
            Some(_) => check.fail(
                Code::DatabaseUnavailable,
                format!(
                    "{source} sets DB_DATABASE to a SQLite file that the frozen base does not have, so the tests cannot open it in the checkout of the verifier. Set DB_DATABASE=:memory: in phpunit.xml."
                ),
            ),
            None => {
                return Check::skipped(
                    "database",
                    "SQLite without DB_DATABASE, so config/database.php decides which file",
                );
            }
        },
        Some(name @ ("pgsql" | "postgres" | "postgresql" | "mysql" | "mariadb" | "sqlsrv")) => {
            if contained {
                check.fail(
                    Code::DatabaseUnavailable,
                    format!(
                        "{source} sets DB_CONNECTION={name}, and the sandbox of the verifier denies every connection, also to 127.0.0.1, so the tests cannot reach the database. Set DB_CONNECTION=sqlite and DB_DATABASE=:memory: in phpunit.xml."
                    ),
                );
                return check;
            }
            let port = value("DB_PORT")
                .and_then(|port| port.parse::<u16>().ok())
                .or_else(|| address.as_ref().and_then(url::Url::port))
                .unwrap_or_else(|| default_port(name));
            let host = host.unwrap_or_else(|| "127.0.0.1".to_owned());
            if answers(&host, port) {
                check.note(format!("{name} answers on port {port} of this machine"));
            } else {
                check.fail(
                    Code::DatabaseUnavailable,
                    format!(
                        "{source} sets DB_CONNECTION={name}, and nothing answers on port {port} of this machine. Start the database for the tests, or set DB_CONNECTION=sqlite and DB_DATABASE=:memory: in phpunit.xml."
                    ),
                );
            }
        }
        _ => {
            return Check::skipped(
                "database",
                "no DB_CONNECTION that a run knows, so config/database.php decides",
            );
        }
    }
    check
}

/// The `DB_` settings of the tests. A value of `phpunit.xml` wins over one of `.env.testing`,
/// because Laravel does not overwrite a variable that is set already.
fn settings(trusted: &Path, base: &[String]) -> Settings {
    let mut settings = Settings::new();
    let has = |file: &str| base.iter().any(|known| known == file);
    let phpunit = ["phpunit.xml", "phpunit.xml.dist"]
        .into_iter()
        .find(|file| has(file));
    if let Some(file) = phpunit {
        for (name, value) in xml_variables(&read(trusted, file)) {
            settings.entry(name).or_insert((value, file));
        }
    }
    if has(".env.testing") {
        for line in read(trusted, ".env.testing").lines() {
            let Some((name, value)) = line.trim().split_once('=') else {
                continue;
            };
            let name = name.trim().trim_start_matches("export ").trim();
            if name.starts_with("DB_") {
                let value = value.trim().trim_matches('"').trim_matches('\'').to_owned();
                settings
                    .entry(name.to_owned())
                    .or_insert((value, ".env.testing"));
            }
        }
    }
    settings
}

/// The `DB_` variables of the `<env>` and `<server>` elements of a `phpunit.xml`.
fn xml_variables(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for element in text.split('<').skip(1) {
        if !(element.starts_with("env ") || element.starts_with("server ")) {
            continue;
        }
        let (Some(name), Some(value)) = (attribute(element, "name"), attribute(element, "value"))
        else {
            continue;
        };
        if name.starts_with("DB_") {
            found.push((name, value));
        }
    }
    found
}

/// The value of an attribute of an element, in double or single quotes.
fn attribute(element: &str, name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let start = format!(" {name}={quote}");
        if let Some(at) = element.find(&start) {
            let rest = &element[at + start.len()..];
            let end = rest.find(quote)?;
            return Some(rest[..end].to_owned());
        }
    }
    None
}

/// Whether a host is this machine.
fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// The port that a database listens on when nothing says another.
fn default_port(connection: &str) -> u16 {
    match connection {
        "mysql" | "mariadb" => 3306,
        "sqlsrv" => 1433,
        _ => 5432,
    }
}

/// Whether a port of this machine takes a connection within two seconds.
fn answers(host: &str, port: u16) -> bool {
    let host = if host.eq_ignore_ascii_case("localhost") {
        "127.0.0.1"
    } else {
        host
    };
    let Ok(addresses) = (host, port).to_socket_addrs() else {
        return false;
    };
    addresses
        .filter(|address| address.ip().is_loopback())
        .any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(2)).is_ok())
}

/// The version of PHP that runs `program`, which has to be at least the one that
/// `vendor/composer/platform_check.php` asks for. Composer writes that file with a line such as
/// `if (!(PHP_VERSION_ID >= 80200)) {`. Nothing of the repository runs here: the run asks `php`
/// for its version and reads the number in the file.
pub(crate) fn check_version(check: &mut Check, trusted: &Path, program: &str) {
    let answer = output_of("php", &["-r", "echo PHP_VERSION_ID, ' ', PHP_VERSION;"]);
    let (id, version) = match answer.as_deref().map(|text| text.trim().split_once(' ')) {
        Ok(Some((id, version))) => match id.parse::<u32>() {
            Ok(id) => (id, version.to_owned()),
            Err(_) => {
                check.fail(
                    Code::ToolchainMissing,
                    format!("{program} runs with php, and php does not say its version."),
                );
                return;
            }
        },
        Ok(None) => {
            check.fail(
                Code::ToolchainMissing,
                format!("{program} runs with php, and php does not say its version."),
            );
            return;
        }
        Err(error) => {
            check.fail(
                Code::ToolchainMissing,
                format!(
                    "{program} runs with php, and php on the PATH that the verifier passes to the commands does not run ({error})."
                ),
            );
            return;
        }
    };
    let wanted = required_php(&read(trusted, "vendor/composer/platform_check.php"));
    match wanted {
        Some(wanted) if id < wanted => check.fail(
            Code::ToolchainMissing,
            format!(
                "{program} runs with PHP {version}, and vendor/composer/platform_check.php asks for PHP {} or later.",
                dotted(wanted)
            ),
        ),
        Some(wanted) => check.note(format!(
            "PHP {version}; the packages ask for {} or later",
            dotted(wanted)
        )),
        None => check.note(format!("PHP {version}")),
    }
}

/// The lowest `PHP_VERSION_ID` that `platform_check.php` accepts.
fn required_php(text: &str) -> Option<u32> {
    let (_, rest) = text.split_once("PHP_VERSION_ID >= ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `80200` as `8.2.0`.
fn dotted(id: u32) -> String {
    format!("{}.{}.{}", id / 10_000, (id / 100) % 100, id % 100)
}

/// The text of a file of the copy, empty when it cannot be read or is larger than 2 MB.
fn read(trusted: &Path, file: &str) -> String {
    let path = trusted.join(file);
    let small = std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= 2 * 1024 * 1024);
    if !small {
        return String::new();
    }
    std::fs::read_to_string(path).unwrap_or_default()
}

#[cfg(test)]
mod tests;

/// Accept a local PostgreSQL default only for the explicit frozen offline-bootstrap
/// contract and a fresh independently confirmed, exact one-file RED under Seatbelt.
/// This is not a relaxation of the network or filesystem sandbox or of host safety.
pub(crate) fn private_offline_proof(
    trusted: &Path,
    task: &Task,
    run_red: impl FnOnce() -> serde_json::Value,
) -> bool {
    use molly_verify::sha256_hex;
    let Some(context) = task
        .bounded_edit
        .as_ref()
        .and_then(|edit| edit.writer_context.as_ref())
    else {
        return false;
    };
    let Some((profile, expected, argv)) = context.offline_phpunit_intake() else {
        return false;
    };
    if profile["profile"] != "seatbelt-offline-sqlite/1"
        || task.verification.len() != 1
        || task.verification[0].cmd != argv
        || argv.len() != 2
        || argv[0] != "vendor/bin/phpunit"
        || expected["path"] != argv[1]
        || !argv[1].starts_with("tests/Unit/")
        || !argv[1].ends_with(".php")
        || argv[1]
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return false;
    }
    let files = [
        ("phpunit.xml", "bootstrap=\"tests/bootstrap.php\""),
        (
            "tests/bootstrap.php",
            "SeatbeltOfflineProfile::applyWhenLoopbackIsDenied()",
        ),
        (
            "tests/Support/SeatbeltOfflineProfile.php",
            "'DB_DATABASE' => ':memory:'",
        ),
    ];
    let Some(hashes) = profile["files_sha256"].as_object() else {
        return false;
    };
    if hashes.len() != files.len()
        || !files.iter().all(|(path, marker)| {
            let bytes = std::fs::read(trusted.join(path)).ok();
            bytes.is_some_and(|bytes| {
                hashes.get(*path).and_then(serde_json::Value::as_str)
                    == Some(sha256_hex(&bytes).as_str())
                    && String::from_utf8_lossy(&bytes).contains(marker)
            })
        })
    {
        return false;
    }
    matches_private_offline_red(&run_red(), expected, argv)
}

fn matches_private_offline_red(
    actual: &serde_json::Value,
    expected: &serde_json::Value,
    argv: &[String],
) -> bool {
    let Some(commands) = actual["commands"].as_array() else {
        return false;
    };
    let Some(signature) = expected["expected_failing_assertion"].as_str() else {
        return false;
    };
    let Some(path) = expected["path"].as_str() else {
        return false;
    };
    actual["isolation"]["mode"] == "macos-seatbelt"
        && actual["isolation"]["network"] == "enforced"
        && actual["isolation"]["self_test"] == "passed"
        && actual["red"]["meaningful"] == true
        && actual["protected_sha256"][path] == expected["test_sha256"]
        && actual["red"]["failing_tests"]
            .as_array()
            .is_some_and(|failing| {
                failing.as_slice() == [expected["observed_failing_case"].clone()]
            })
        && commands.len() == 1
        && commands[0]["cmd"] == serde_json::json!(argv)
        && commands[0]["exit_code"] == 1
        && !signature.is_empty()
        && commands[0]["stdout_tail"]
            .as_str()
            .is_some_and(|stdout| stdout.contains(signature))
        && commands[0]["stderr_tail"].as_str().is_some_and(|stderr| {
            stderr
                .contains("Loopback connect denied (EPERM, Seatbelt): running on in-memory SQLite")
        })
}
