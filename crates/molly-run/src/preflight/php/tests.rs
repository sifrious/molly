//! The checks of the preflight for a PHP project: its packages (MME-9774), its built assets and
//! its database.

use std::os::unix::fs::symlink;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;
use crate::preflight::tests::{codes, files, task};
use crate::testing::Dir;

const PINT: &str = "vendor/bin/pint";

/// A list of packages as Composer writes it.
fn list(packages: &[Value]) -> String {
    json!({"packages": packages, "dev": true}).to_string()
}

fn tool(version: &str) -> Value {
    json!({"name": "acme/tool", "version": version, "install-path": "../acme/tool",
           "autoload": {"psr-4": {"Acme\\Tool\\": "src/"}}})
}

/// A folder with `composer.lock`, `vendor/` with one package, and its copy `trusted`, as a run
/// without a commit makes it: every file, without the links in `vendor/`.
struct Folder {
    _dir: Dir,
    fixture: PathBuf,
    trusted: PathBuf,
}

impl Folder {
    fn new(label: &str, linked: &[Value]) -> Self {
        let dir = Dir::new(label);
        let (fixture, trusted) = (dir.0.join("calc"), dir.0.join("trusted"));
        let mut installed = vec![tool("1.2.0")];
        installed.extend(linked.iter().cloned());
        let text = list(&installed);
        files(
            &fixture,
            &[
                ("composer.lock", &text),
                ("vendor/composer/installed.json", &text),
                ("vendor/acme/tool/src/Tool.php", "<?php"),
                ("vendor/bin/pint!", "#!/bin/sh\n"),
            ],
        );
        for package in linked {
            let name = package["name"].as_str().expect("a name");
            let short = name.trim_start_matches("acme/");
            files(
                &fixture,
                &[(&format!("packages/{short}/src/A.php"), "<?php")],
            );
            symlink(
                format!("../../packages/{short}"),
                fixture.join("vendor").join(name),
            )
            .expect("a link");
        }
        Self {
            _dir: dir,
            fixture,
            trusted,
        }
    }

    /// The copy of the folder, as `materialize` makes it.
    fn copied(self) -> Self {
        for file in ["composer.lock", "packages/linked/src/A.php"] {
            let from = self.fixture.join(file);
            if from.exists() {
                let to = self.trusted.join(file);
                std::fs::create_dir_all(to.parent().expect("a parent")).expect("mkdir");
                std::fs::copy(from, to).expect("copy");
            }
        }
        molly_verify::copy_vendor(&self.fixture.join("vendor"), &self.trusted.join("vendor"))
            .expect("a copy");
        self
    }

    fn check(&self, from_folder: bool) -> Check {
        vendor(
            &task(&[&[PINT, "--test"]]),
            &self.fixture,
            &self.trusted,
            from_folder,
            PINT,
        )
    }
}

fn linked(name: &str, autoload: Value, providers: &[&str]) -> Value {
    json!({"name": name, "version": "dev-main", "install-path": format!("../{name}"),
           "dist": {"type": "path", "url": "../packages/x", "reference": null},
           "autoload": autoload, "extra": {"laravel": {"providers": providers}}})
}

#[test]
fn the_packages_of_the_lock_pass() {
    let folder = Folder::new("php-vendor-same", &[]).copied();
    let check = folder.check(false);
    assert_eq!(check.status(), "passed", "{check:?}");
    assert_eq!(
        check.note.as_deref(),
        Some("vendor/composer/installed.json names the 1 packages that composer.lock names")
    );
}

#[test]
fn a_folder_without_vendor_is_told_to_install_it() {
    let folder = Folder::new("php-vendor-none", &[]);
    std::fs::remove_dir_all(folder.fixture.join("vendor")).expect("remove");
    let folder = Folder {
        trusted: folder.fixture.clone(),
        ..folder
    };
    let check = folder.check(false);
    assert_eq!(codes(&check), ["vendor_unavailable"]);
    assert_eq!(
        check.failures[0].message,
        "repo calc: verification runs vendor/bin/pint, and repo has no vendor/, so no program of Composer is there. Run composer install in repo."
    );
}

/// Without a commit, `vendor/` of the folder has to have the packages of its own lock.
#[test]
fn other_packages_than_the_lock_names_are_a_wrong_lock() {
    let folder = Folder::new("php-vendor-other", &[]);
    files(
        &folder.fixture,
        &[("composer.lock", &list(&[tool("1.3.0")]))],
    );
    let check = folder.copied().check(false);
    assert_eq!(codes(&check), ["composer_lock_mismatch"]);
    assert_eq!(
        check.failures[0].message,
        "repo calc: verification runs vendor/bin/pint, and vendor/ does not have the packages that composer.lock names: acme/tool is 1.2.0 and not 1.3.0. Run composer install in repo."
    );
}

/// Nothing says which packages the folder needs then. The run goes on and says so.
#[test]
fn a_folder_without_a_lock_gets_a_warning() {
    let folder = Folder::new("php-vendor-no-lock", &[]);
    std::fs::remove_file(folder.fixture.join("composer.lock")).expect("remove");
    let check = folder.copied().check(false);
    assert_eq!(check.status(), "passed");
    let warned: Vec<&str> = check.warnings.iter().map(|w| w.code.as_str()).collect();
    assert_eq!(warned, ["composer_lock_missing"]);
}

/// With a commit, `vendor/` of the folder has to have the packages of the lock of the commit.
#[test]
fn with_a_commit_the_folder_is_compared_with_the_lock_of_the_commit() {
    let folder = Folder::new("php-vendor-commit", &[]);
    files(
        &folder.trusted,
        &[("composer.lock", &list(&[tool("1.3.0")]))],
    );
    let check = folder.check(true);
    assert_eq!(codes(&check), ["composer_lock_mismatch"]);
    assert!(
        check.failures[0]
            .message
            .contains("does not have the packages that composer.lock of this commit names: acme/tool is 1.2.0 and not 1.3.0. Check out this commit"),
        "{check:?}"
    );

    std::fs::remove_file(folder.trusted.join("composer.lock")).expect("remove");
    let check = folder.check(true);
    assert_eq!(codes(&check), ["composer_lock_missing"]);
    assert!(
        check.failures[0]
            .message
            .ends_with("this commit has no composer.lock, so it does not say which packages it needs. Leave out revision, and give the task a copy of the repository with its vendor/."),
        "{check:?}"
    );
}

/// MME-9774, without a commit: the copy leaves the link out, and the tests load the package.
#[test]
fn a_linked_package_that_the_tests_load_is_refused_with_the_command() {
    let autoload = json!({"psr-4": {"Acme\\Linked\\": "src/"}});
    let packages = [
        linked(
            "acme/linked",
            autoload,
            &["Acme\\Linked\\LinkedServiceProvider"],
        ),
        linked("acme/assets", json!({}), &[]),
    ];
    let check = Folder::new("php-vendor-linked", &packages)
        .copied()
        .check(false);
    assert_eq!(codes(&check), ["linked_package_missing"]);
    assert_eq!(
        check.failures[0].message,
        "repo calc: verification runs vendor/bin/pint, and acme/linked (vendor/acme/linked: autoload, Laravel provider). Each of these packages is a link in vendor/ to a Composer path repository, and the tests load it when they start. A copy of vendor/ leaves links out, so the tests would start without it. Install with COMPOSER_MIRROR_PATH_REPOS=1 composer install, so that Composer copies each package into vendor/."
    );
    let warned: Vec<&str> = check.warnings.iter().map(|w| w.code.as_str()).collect();
    assert_eq!(warned, ["linked_package_left_out"]);
    assert!(
        check.warnings[0]
            .message
            .contains("acme/assets (vendor/acme/assets: nothing loads it)")
    );
}

/// MME-9774, with a commit: the same rule for the packages that come from the folder.
#[test]
fn a_linked_package_is_refused_with_a_commit_too() {
    let files_list = json!({"files": ["src/helpers.php"]});
    let packages = [linked("acme/linked", files_list, &[])];
    let folder = Folder::new("php-vendor-linked-commit", &packages);
    let lock = std::fs::read(folder.fixture.join("composer.lock")).expect("lock");
    std::fs::create_dir_all(&folder.trusted).expect("mkdir");
    std::fs::write(folder.trusted.join("composer.lock"), lock).expect("lock");
    molly_verify::copy_vendor(
        &folder.fixture.join("vendor"),
        &folder.trusted.join("vendor"),
    )
    .expect("a copy");
    let check = folder.check(true);
    assert_eq!(codes(&check), ["linked_package_missing"]);
    assert!(
        check.failures[0]
            .message
            .contains("acme/linked (vendor/acme/linked: autoload)")
    );
    assert!(
        check.failures[0]
            .message
            .contains("COMPOSER_MIRROR_PATH_REPOS=1 composer install")
    );
}

/// A package that nothing loads only gets a warning, and the run goes on.
#[test]
fn a_linked_package_that_nothing_loads_is_a_warning() {
    let packages = [linked("acme/assets", json!({"psr-4": {}}), &[])];
    let check = Folder::new("php-vendor-assets", &packages)
        .copied()
        .check(false);
    assert_eq!(check.status(), "passed", "{check:?}");
    assert_eq!(check.warnings.len(), 1);
    assert_eq!(check.warnings[0].code, Code::LinkedPackageLeftOut);
}

fn base(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

const VIEW: &str = "resources/views/welcome.blade.php";
const WITH_VITE: &str = "<html><head>@vite(['resources/css/app.css'])</head></html>";

/// A minimal PHP project has no Vite, and nothing is asked about it.
#[test]
fn a_project_without_vite_skips_the_check() {
    let dir = Dir::new("php-vite-none");
    files(
        &dir.0,
        &[
            (VIEW, WITH_VITE),
            (
                "package.json",
                r#"{"devDependencies": {"tailwindcss": "4"}}"#,
            ),
        ],
    );
    let check = vite(&dir.0, &base(&[VIEW, "package.json"]));
    assert_eq!(check.status(), "skipped");
}

#[test]
fn views_that_call_vite_need_the_built_assets() {
    let dir = Dir::new("php-vite");
    files(
        &dir.0,
        &[
            (VIEW, WITH_VITE),
            ("package.json", r#"{"devDependencies": {"vite": "7"}}"#),
            ("tests/TestCase.php", "<?php abstract class TestCase {}"),
        ],
    );
    let declared = ["package.json", VIEW, "tests/TestCase.php"];
    let check = vite(&dir.0, &base(&declared));
    assert_eq!(codes(&check), ["missing_vite_assets"]);
    assert!(
        check.failures[0]
            .message
            .starts_with("resources/views/welcome.blade.php calls @vite, and the frozen base has no public/build/manifest.json and no public/hot."),
        "{check:?}"
    );

    // The built assets are committed.
    let built = [&declared[..], &["public/build/manifest.json"]].concat();
    assert_eq!(vite(&dir.0, &base(&built)).status(), "passed");
    // The tests do without them.
    files(
        &dir.0,
        &[(
            "tests/TestCase.php",
            "<?php abstract class TestCase { protected function setUp(): void { parent::setUp(); $this->withoutVite(); } }",
        )],
    );
    assert_eq!(
        vite(&dir.0, &base(&declared)).note.as_deref(),
        Some("tests/TestCase.php calls withoutVite")
    );
    // No view calls @vite.
    files(
        &dir.0,
        &[
            (VIEW, "<html></html>"),
            ("vite.config.js", "export default {}"),
        ],
    );
    let check = vite(&dir.0, &base(&["vite.config.js", VIEW]));
    assert_eq!(check.status(), "passed");
}

fn phpunit(variables: &[(&str, &str)]) -> String {
    let mut text = "<?xml version=\"1.0\"?>\n<phpunit>\n  <php>\n    <env name=\"APP_ENV\" value=\"testing\"/>\n".to_owned();
    for (name, value) in variables {
        text.push_str(&format!("    <env name=\"{name}\" value=\"{value}\"/>\n"));
    }
    text.push_str("  </php>\n</phpunit>\n");
    text
}

/// The database of the tests for these settings of `phpunit.xml`.
fn database_of(label: &str, variables: &[(&str, &str)], contained: bool) -> Check {
    let dir = Dir::new(label);
    files(&dir.0, &[("phpunit.xml", &phpunit(variables))]);
    database(&dir.0, &base(&["phpunit.xml"]), contained)
}

#[test]
fn sqlite_in_memory_is_a_disposable_database() {
    let check = database_of(
        "php-db-memory",
        &[("DB_CONNECTION", "sqlite"), ("DB_DATABASE", ":memory:")],
        true,
    );
    assert_eq!(check.status(), "passed", "{check:?}");
}

#[test]
fn a_project_without_database_settings_skips_the_check() {
    let check = database_of("php-db-none", &[], true);
    assert_eq!(check.status(), "skipped");
}

/// A host that is not this machine can be a production database.
#[test]
fn a_database_on_another_host_is_unsafe() {
    for variables in [
        &[
            ("DB_CONNECTION", "pgsql"),
            ("DB_HOST", "db.example.com"),
            ("DB_PASSWORD", "secret"),
        ][..],
        &[("DB_URL", "postgres://app:secret@10.0.0.5:5432/app")],
    ] {
        for contained in [true, false] {
            let check = database_of("php-db-unsafe", variables, contained);
            assert_eq!(codes(&check), ["database_unsafe"], "{variables:?}");
            let said = &check.failures[0].message;
            assert!(
                said.starts_with(
                    "phpunit.xml sets the database of the tests to a host that is not this machine."
                ),
                "{said}"
            );
            assert!(
                !said.contains("secret") && !said.contains("example.com"),
                "{said}"
            );
        }
    }
}

/// The sandbox of the verifier denies every connection, also to this machine.
#[test]
fn a_database_server_cannot_be_reached_in_the_sandbox() {
    let variables = [
        ("DB_CONNECTION", "pgsql"),
        ("DB_HOST", "127.0.0.1"),
        ("DB_PORT", "5432"),
    ];
    let check = database_of("php-db-sandbox", &variables, true);
    assert_eq!(codes(&check), ["database_unavailable"]);
    assert!(
        check.failures[0]
            .message
            .contains("the sandbox of the verifier denies every connection")
    );
}

/// Without the sandbox the port of this machine has to answer.
#[test]
fn a_database_server_without_the_sandbox_has_to_answer() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let open = listener.local_addr().expect("addr").port().to_string();
    let check = database_of(
        "php-db-open",
        &[("DB_CONNECTION", "mysql"), ("DB_PORT", &open)],
        false,
    );
    assert_eq!(check.status(), "passed", "{check:?}");
    drop(listener);

    let closed = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr());
    let closed = closed.expect("addr").port().to_string();
    let check = database_of(
        "php-db-closed",
        &[("DB_CONNECTION", "pgsql"), ("DB_PORT", &closed)],
        false,
    );
    assert_eq!(codes(&check), ["database_unavailable"]);
}

/// The checkout of the verifier has only the files of the base.
#[test]
fn a_sqlite_file_has_to_be_in_the_base() {
    let variables = [
        ("DB_CONNECTION", "sqlite"),
        ("DB_DATABASE", "database/testing.sqlite"),
    ];
    let check = database_of("php-db-file", &variables, true);
    assert_eq!(codes(&check), ["database_unavailable"]);

    let dir = Dir::new("php-db-file-there");
    files(
        &dir.0,
        &[
            ("phpunit.xml", &phpunit(&variables)),
            ("database/testing.sqlite", ""),
        ],
    );
    let there = base(&["phpunit.xml", "database/testing.sqlite"]);
    assert_eq!(database(&dir.0, &there, true).status(), "passed");
}

/// `.env.testing` fills in what `phpunit.xml` does not set.
#[test]
fn a_committed_env_testing_counts_after_phpunit_xml() {
    let dir = Dir::new("php-db-env-testing");
    files(
        &dir.0,
        &[
            ("phpunit.xml", &phpunit(&[("DB_CONNECTION", "sqlite")])),
            (
                ".env.testing",
                "APP_KEY=x\nDB_CONNECTION=pgsql\nDB_HOST=prod.internal\nDB_DATABASE=:memory:\n",
            ),
        ],
    );
    let check = database(&dir.0, &base(&["phpunit.xml", ".env.testing"]), true);
    assert_eq!(codes(&check), ["database_unsafe"]);
    assert!(
        check.failures[0].message.starts_with(".env.testing sets"),
        "{check:?}"
    );

    files(&dir.0, &[(".env.testing", "DB_DATABASE=\":memory:\"\n")]);
    let check = database(&dir.0, &base(&["phpunit.xml", ".env.testing"]), true);
    assert_eq!(check.status(), "passed", "{check:?}");
}

#[test]
fn the_number_of_platform_check_is_read_as_a_version() {
    assert_eq!(
        required_php("if (!(PHP_VERSION_ID >= 80200)) {"),
        Some(80200)
    );
    assert_eq!(required_php("<?php // nothing"), None);
    assert_eq!(dotted(80412), "8.4.12");
}

#[test]
fn private_offline_db_admission_requires_exact_seatbelt_assertion_evidence() {
    use serde_json::json;

    let path = "tests/Unit/ThingsTest.php";
    let argv = vec!["vendor/bin/phpunit".to_owned(), path.to_owned()];
    let case = "Tests\\Unit\\ThingsTest::test_plan";
    let expected = json!({
        "path":path, "test_sha256":"protected-test", "observed_failing_case":case,
        "expected_failing_assertion":"expected a warning"
    });
    let protected = serde_json::Value::Object(
        [(path.to_owned(), json!("protected-test"))]
            .into_iter()
            .collect(),
    );
    let observed = json!({
        "isolation":{"mode":"macos-seatbelt","network":"enforced","self_test":"passed"},
        "red":{"meaningful":true,"failing_tests":[case]},
        "protected_sha256": protected,
        "commands":[{"cmd":argv,"exit_code":1,"stdout_tail":"expected a warning",
        "stderr_tail":"Loopback connect denied (EPERM, Seatbelt): running on in-memory SQLite"}]
    });
    assert!(super::matches_private_offline_red(
        &observed, &expected, &argv
    ));

    // A DB-dependent test fails at bootstrap, not at the exact planned assertion.
    let mut database_dependent = observed.clone();
    database_dependent["red"]["meaningful"] = json!(false);
    database_dependent["red"]["failing_tests"] = json!([]);
    database_dependent["commands"][0]["stdout_tail"] = json!("SQLSTATE connection refused");
    assert!(!super::matches_private_offline_red(
        &database_dependent,
        &expected,
        &argv
    ));
    let mut different_case = observed.clone();
    different_case["red"]["failing_tests"] = json!(["Tests\\OtherTest::test_wrong"]);
    assert!(!super::matches_private_offline_red(
        &different_case,
        &expected,
        &argv
    ));
    let mut network_allowed = observed.clone();
    network_allowed["isolation"]["network"] = json!("not_enforced");
    assert!(!super::matches_private_offline_red(
        &network_allowed,
        &expected,
        &argv
    ));
}
