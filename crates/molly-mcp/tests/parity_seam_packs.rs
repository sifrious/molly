//! MME-9516: the seam pack operations of `molly_seam_read` and `molly_seam` against the PHP server.
//!
//! Each test builds temp workspaces (composer locks, application overrides, broken packs, project
//! files), sends the same requests to `testbench mcp:start molly` and to the Rust server, and
//! asserts every response line is byte-identical. When the PHP oracle cannot run here the test
//! says why and passes without comparing.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Fixture, assert_parity, call, request, rust_lines};
use serde_json::{Value, json};

fn fixture() -> Option<Fixture> {
    match Fixture::build() {
        Ok(fixture) => Some(fixture),
        Err(reason) => {
            eprintln!("SKIPPED parity_seam_packs: the PHP oracle is unavailable: {reason}");
            None
        }
    }
}

fn write(path: &Path, contents: impl AsRef<[u8]>) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, contents).expect("write");
}

fn lock(workspace: &Path, laravel: &str) {
    let lock = json!({
        "packages": [{"name": "laravel/framework", "version": laravel}, {"name": "livewire/livewire", "version": "v4.0.0"}],
        "packages-dev": [{"name": "pestphp/pest", "version": "v3.0.0"}],
    });
    write(
        &workspace.join("composer.lock"),
        serde_json::to_string_pretty(&lock).unwrap(),
    );
}

fn workspace(fixture: &Fixture, name: &str, laravel: &str) -> PathBuf {
    let path = fixture.root.join(format!("ws-{name}"));
    std::fs::create_dir_all(&path).unwrap();
    let path = path.canonicalize().unwrap();
    lock(&path, laravel);
    path
}

fn bundled(fixture: &Fixture, id: &str) -> PathBuf {
    fixture.repo.join("resources/seams/packs").join(id)
}

fn copy_pack(fixture: &Fixture, id: &str, workspace: &Path, as_id: &str) -> PathBuf {
    let target = workspace.join("resources/molly/seams").join(as_id);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    let status = Command::new("cp")
        .arg("-R")
        .arg(bundled(fixture, id))
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    target
}

fn edit_json(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    change(&mut value);
    std::fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

fn read_op(id: i64, arguments: Value) -> Value {
    call(id, "molly_seam_read", arguments)
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Parity on error-only requests proves nothing, so each test names the outcomes its requests must reach.
fn assert_reaches(lines: &[String], needles: &[&str]) {
    let all = lines.join("\n");
    for needle in needles {
        assert!(all.contains(needle), "no response contains {needle}");
    }
}

const COMMANDS: &str = "laravel-framework/commands";
const CONTROLLERS: &str = "laravel-framework/controllers";

/// The application packs used by the override tests, with one fault each.
fn override_workspace(fixture: &Fixture) -> PathBuf {
    let ws = workspace(fixture, "over", "v13.2.0");
    // A valid override with one edited file.
    let edited = copy_pack(fixture, COMMANDS, &ws, COMMANDS);
    write(
        &edited.join("instructions.md"),
        "# Edited\n\nLocal instructions.\n",
    );
    // The recorded original differs from both the local file and the package file: a three-way conflict.
    edit_json(&edited.join("publication.json"), |p| {
        p["files"]["instructions.md"] = json!("# Original\n")
    });
    // An override missing a required file.
    let incomplete = copy_pack(fixture, CONTROLLERS, &ws, CONTROLLERS);
    std::fs::remove_file(incomplete.join("plan.json")).unwrap();
    // An application-only pack that is valid.
    let widgets = copy_pack(fixture, CONTROLLERS, &ws, "acme/widgets");
    edit_json(&widgets.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/widgets")
    });
    std::fs::remove_file(widgets.join("publication.json")).unwrap();
    // An application pack with a partly matching publication record.
    let published = copy_pack(fixture, CONTROLLERS, &ws, "acme/published");
    edit_json(&published.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/published")
    });
    edit_json(&published.join("publication.json"), |p| {
        p["files"]["plan.json"] = json!("not the plan");
        p["pack_version"] = json!("0.9.0");
    });
    // Manifest faults.
    let bad = copy_pack(fixture, CONTROLLERS, &ws, "acme/badmanifest");
    edit_json(&bad.join("manifest.json"), |m| {
        m.as_object_mut().unwrap().remove("seam_id");
        m["pack_version"] = json!("1.0");
        m["guide_url"] = json!("http://insecure.test");
        m["tickets"]["extra"] = json!("MME-1");
        m["tickets"]["parent"] = json!("nope");
        m["capabilities"] = json!([]);
        m["package"]["extra"] = json!("x");
    });
    let wrong_files = copy_pack(fixture, CONTROLLERS, &ws, "acme/wrongfiles");
    edit_json(&wrong_files.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/wrongfiles");
        m["files"] = json!(["manifest.json"]);
    });
    let schema_version = copy_pack(fixture, CONTROLLERS, &ws, "acme/badschemaversion");
    edit_json(&schema_version.join("manifest.json"), |m| {
        m["schema_version"] = json!(2)
    });
    let invalid_json = copy_pack(fixture, CONTROLLERS, &ws, "acme/badjson");
    write(&invalid_json.join("manifest.json"), "{ not json");
    let list_json = copy_pack(fixture, CONTROLLERS, &ws, "acme/listjson");
    write(&list_json.join("manifest.json"), "[1, 2]");
    // Plan faults.
    let cycle = copy_pack(fixture, CONTROLLERS, &ws, "acme/badplan");
    edit_json(&cycle.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/badplan")
    });
    edit_json(&cycle.join("plan.json"), |p| {
        p["steps"][0]["after"] = json!(["pre"]);
    });
    let duplicate = copy_pack(fixture, CONTROLLERS, &ws, "acme/dupsteps");
    edit_json(&duplicate.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/dupsteps")
    });
    edit_json(&duplicate.join("plan.json"), |p| {
        p["steps"][1]["id"] = json!("harness");
        p["steps"][2]["handler"] = json!(7);
        p["extra"] = json!(true);
    });
    // Schema faults.
    let draft = copy_pack(fixture, CONTROLLERS, &ws, "acme/olddraft");
    edit_json(&draft.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/olddraft")
    });
    edit_json(&draft.join("input.schema.json"), |s| {
        s["$schema"] = json!("http://json-schema.org/draft-07/schema#")
    });
    let remote = copy_pack(fixture, CONTROLLERS, &ws, "acme/remoteref");
    edit_json(&remote.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/remoteref")
    });
    edit_json(&remote.join("input.schema.json"), |s| {
        s["properties"]["name"] = json!({"$ref": "https://example.test/x.json"})
    });
    // File faults.
    let big = copy_pack(fixture, CONTROLLERS, &ws, "acme/toobig");
    edit_json(&big.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/toobig")
    });
    write(&big.join("instructions.md"), "x".repeat(262_145));
    let binary = copy_pack(fixture, CONTROLLERS, &ws, "acme/binary");
    edit_json(&binary.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/binary")
    });
    write(&binary.join("instructions.md"), [0xff_u8, 0xfe, 0x41]);
    // Package faults.
    let versions = copy_pack(fixture, CONTROLLERS, &ws, "acme/badrange");
    edit_json(&versions.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/badrange");
        m["package"]["versions"] = json!("banana");
    });
    let old = copy_pack(fixture, CONTROLLERS, &ws, "acme/oldrange");
    edit_json(&old.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/oldrange");
        m["package"]["versions"] = json!("^10.0 || ~11.2");
    });
    let missing = copy_pack(fixture, CONTROLLERS, &ws, "acme/otherpackage");
    edit_json(&missing.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/otherpackage");
        m["package"]["name"] = json!("acme/nothing");
    });
    let livewire = copy_pack(fixture, CONTROLLERS, &ws, "acme/livewire");
    edit_json(&livewire.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/livewire");
        m["package"]["name"] = json!("livewire/livewire");
        m["package"]["versions"] = json!(">=3.0 <5.0");
    });
    // Template and adapter faults.
    let template = copy_pack(fixture, CONTROLLERS, &ws, "acme/twocases");
    edit_json(&template.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/twocases")
    });
    write(
        &template.join("templates/feature.pest.stub"),
        "<?php\n{{cases}}\n{{cases}}\n",
    );
    let code = copy_pack(fixture, CONTROLLERS, &ws, "acme/phpcode");
    edit_json(&code.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/phpcode")
    });
    write(
        &code.join("templates/feature.pest.stub"),
        "<?php\n\necho 'x';\n{{cases}}\n",
    );
    let commented = copy_pack(fixture, CONTROLLERS, &ws, "acme/commented");
    edit_json(&commented.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/commented")
    });
    write(
        &commented.join("templates/feature.pest.stub"),
        "<?php\n\n/** Doc. */\n// line\n# hash\n/* block */\n{{cases}}\n",
    );
    let adapter = copy_pack(fixture, CONTROLLERS, &ws, "acme/grpc");
    edit_json(&adapter.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/grpc");
        m["adapter"] = json!("grpc");
    });
    let console = copy_pack(fixture, COMMANDS, &ws, "acme/console");
    edit_json(&console.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/console")
    });
    let extra_required = copy_pack(fixture, CONTROLLERS, &ws, "acme/stricter");
    edit_json(&extra_required.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/stricter")
    });
    edit_json(&extra_required.join("input.schema.json"), |s| {
        s["required"].as_array_mut().unwrap().push(json!("owner"));
        s["properties"]["owner"] = json!({"type": "string", "minLength": 3});
        s["additionalProperties"] = json!(true);
    });
    let weak = copy_pack(fixture, CONTROLLERS, &ws, "acme/weak");
    edit_json(&weak.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/weak")
    });
    edit_json(&weak.join("input.schema.json"), |s| {
        *s = json!({"$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object"});
    });
    let unusual = copy_pack(fixture, CONTROLLERS, &ws, "acme/unusual");
    edit_json(&unusual.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/unusual")
    });
    edit_json(&unusual.join("input.schema.json"), |s| {
        s["oneOf"] = json!([{"type": "object"}])
    });
    // A directory that is not a valid ID is listed with an error.
    copy_pack(fixture, CONTROLLERS, &ws, "Acme/Upper");
    // Project files for validate.
    write(
        &ws.join("app/Console/ReadyCommand.php"),
        "<?php\n\nclass ReadyCommand {}\n",
    );
    write(
        &ws.join("app/Http/Controllers/PingController.php"),
        "<?php\n\nclass PingController {}\n",
    );
    write(&ws.join("routes/web.php"), "<?php\n");
    ws
}

fn commands_contract() -> Value {
    json!({
        "schema_version": 1, "name": "Readiness", "symbol": "App\\Console\\ReadyCommand",
        "path": "app/Console/ReadyCommand.php", "target_state": "existing",
        "test_path": "tests/Feature/ReadinessTest.php", "production_paths": ["app/Console/ReadyCommand.php"],
        "accepted_state": {}, "fixtures": [],
        "cases": [
            {"id": "ready", "description": "reports readiness", "command": "readiness:check", "arguments": {},
             "expected": {"output": "Ready", "exit": 0}, "before": {"output": "Not ready", "exit": 1}},
            {"id": "quirks", "description": "it's a \\ test \"quoted\"\nline", "command": "readiness:check", "arguments": {"--mode": "fast", "name": "O'Brien", "--verbose": true, "count": 3, "tags": ["a", "b"]},
             "expected": {"output": "Ready \\ it's", "exit": 2}, "before": {"output": "", "exit": 1}},
        ],
        "negative_control": {"path": "app/Console/ReadyCommand.php", "find": "'Ready'", "replace": "'Not ready'", "case_id": "ready"},
    })
}

fn controllers_contract() -> Value {
    json!({
        "schema_version": 1, "name": "Ping", "symbol": "App\\Http\\Controllers\\PingController",
        "path": "app/Http/Controllers/PingController.php", "target_state": "existing",
        "test_path": "tests/Feature/PingTest.php",
        "production_paths": ["app/Http/Controllers/PingController.php", "routes/web.php"],
        "accepted_state": {}, "fixtures": [],
        "cases": [
            {"id": "pong", "description": "answers ping", "method": "GET", "uri": "/ping", "input": {},
             "expected": {"status": 200, "json": {"ok": true, "items": [1, 2.5, "x"], "nested": {"k": null, "e": {}}}},
             "before": {"status": 404}},
            {"id": "create", "description": "creates", "method": "POST", "uri": "/things", "input": {"name": "A", "tags": ["x"]},
             "expected": {"status": 201, "json": {"id": 1}}, "before": {"status": 405}},
        ],
        "negative_control": {"path": "routes/web.php", "find": "ping", "replace": "pong", "case_id": "pong"},
    })
}

fn with(mut value: Value, change: impl FnOnce(&mut Value)) -> Value {
    change(&mut value);
    value
}

#[test]
fn list_inspect_and_compare_match_php() {
    let Some(fixture) = fixture() else { return };
    let ok = workspace(&fixture, "ok", "v13.2.0");
    let old = workspace(&fixture, "old", "11.0.0");
    let beta = workspace(&fixture, "beta", "v14.0.0-beta1");
    let rc = workspace(&fixture, "rc", "12.0.0-RC1");
    let over = override_workspace(&fixture);
    let nolock = fixture.root.join("ws-nolock");
    std::fs::create_dir_all(&nolock).unwrap();
    let nopackage = fixture.root.join("ws-nopackage");
    std::fs::create_dir_all(&nopackage).unwrap();
    write(
        &nopackage.join("composer.lock"),
        json!({"packages": [{"name": "other/x", "version": "1.0.0"}]}).to_string(),
    );
    let badlock = fixture.root.join("ws-badlock");
    std::fs::create_dir_all(&badlock).unwrap();
    write(&badlock.join("composer.lock"), "{nope");
    let linked = workspace(&fixture, "linked", "v13.2.0");
    std::fs::create_dir_all(linked.join("resources/molly")).unwrap();
    std::os::unix::fs::symlink(
        fixture.root.join("ws-ok"),
        linked.join("resources/molly/seams"),
    )
    .unwrap();
    let linked_pack = workspace(&fixture, "linkedpack", "v13.2.0");
    std::fs::create_dir_all(linked_pack.join("resources/molly/seams/laravel-framework")).unwrap();
    std::os::unix::fs::symlink(
        bundled(&fixture, COMMANDS),
        linked_pack.join("resources/molly/seams/laravel-framework/commands"),
    )
    .unwrap();
    let filepack = workspace(&fixture, "filepack", "v13.2.0");
    write(
        &filepack.join("resources/molly/seams/laravel-framework/commands"),
        "not a directory",
    );
    let missing = fixture.root.join("ws-does-not-exist");
    let plain_file = fixture.root.join("plain.txt");
    write(&plain_file, "x");

    let mut requests = Vec::new();
    let mut id = 0;
    let mut push = |arguments: Value| {
        id += 1;
        requests.push(read_op(id, arguments));
    };
    for workspace in [
        &ok,
        &old,
        &beta,
        &rc,
        &over,
        &nolock,
        &nopackage,
        &badlock,
        &linked,
        &linked_pack,
        &filepack,
        &missing,
        &plain_file,
    ] {
        let workspace = path_text(workspace);
        push(json!({"operation": "list", "workspace": workspace}));
        for seam in [COMMANDS, CONTROLLERS] {
            push(json!({"operation": "inspect", "workspace": workspace, "seam": seam}));
            push(json!({"operation": "compare", "workspace": workspace, "seam": seam}));
        }
    }
    for seam in [
        "acme/widgets",
        "acme/published",
        "acme/badmanifest",
        "acme/wrongfiles",
        "acme/badschemaversion",
        "acme/badjson",
        "acme/listjson",
        "acme/badplan",
        "acme/dupsteps",
        "acme/olddraft",
        "acme/remoteref",
        "acme/toobig",
        "acme/binary",
        "acme/badrange",
        "acme/oldrange",
        "acme/otherpackage",
        "acme/livewire",
        "acme/twocases",
        "acme/phpcode",
        "acme/commented",
        "acme/grpc",
        "acme/console",
        "acme/stricter",
        "acme/weak",
        "acme/unusual",
        "acme/nothing",
        "Acme/Upper",
        "acme/Upper",
        "acme",
        "a/b/c",
        "",
        "acme/widgets\n",
        "-a/b",
        "a-/b",
        "a--b/c",
    ] {
        push(json!({"operation": "inspect", "workspace": path_text(&over), "seam": seam}));
        push(json!({"operation": "compare", "workspace": path_text(&over), "seam": seam}));
        push(json!({"operation": "inspect", "workspace": path_text(&ok), "seam": seam}));
    }
    push(json!({"operation": "inspect", "workspace": path_text(&over), "seam": "x".repeat(161)}));
    push(json!({"operation": "inspect", "workspace": path_text(&over)}));
    push(json!({"operation": "list"}));
    push(json!({"operation": "inspect", "workspace": 5, "seam": COMMANDS}));
    push(json!({"operation": "inspect", "workspace": "relative/path", "seam": COMMANDS}));
    push(
        json!({"operation": "compare", "workspace": path_text(&over), "seam": COMMANDS, "extra": 1}),
    );
    // The same read operations through molly_seam.
    requests.push(call(
        900,
        "molly_seam",
        json!({"operation": "list", "workspace": path_text(&over)}),
    ));
    requests.push(call(
        901,
        "molly_seam",
        json!({"operation": "inspect", "workspace": path_text(&ok), "seam": COMMANDS}),
    ));
    requests.push(call(
        902,
        "molly_seam",
        json!({"operation": "compare", "workspace": path_text(&over), "seam": COMMANDS}),
    ));
    let lines = assert_parity(&fixture, "list inspect compare", &requests);
    assert!(lines.len() > 150, "{}", lines.len());
    assert_reaches(
        &lines,
        &[
            "VERSION_UNSUPPORTED",
            "PACKAGE_UNAVAILABLE",
            "PATH_OUTSIDE_WORKSPACE",
            "WORKSPACE_INVALID",
            "COMPOSER_LOCK_INVALID",
            "INSTRUCTION_UPGRADE_CONFLICT",
            "INSTRUCTION_SCHEMA_UNSUPPORTED",
            "INSTRUCTION_OVERRIDE_INCOMPLETE",
            "INPUT_INVALID",
            "INSTRUCTION_PACK_INVALID",
            "The manifest contains an invalid package version constraint",
            "exceeds the configured byte limit",
            "readable UTF-8 text",
            "Cycles are not allowed",
            "Schema references must stay inside the same file",
            "The application pack must be a complete directory",
            "\\\"source\\\":\\\"application\\\"",
            "\\\"source\\\":\\\"package\\\"",
            "\\\"local_changes\\\":[\\\"instructions.md\\\"]",
            "\\\"conflict\\\":true",
            "\\\"conflict\\\":false",
            "must contain a JSON object",
            "contains invalid JSON",
            "has a duplicate value",
        ],
    );
}

#[test]
fn resources_match_php() {
    let Some(fixture) = fixture() else { return };
    let read = |id: i64, uri: &str| request(id, "resources/read", json!({"uri": uri}));
    let requests = vec![
        read(1, "molly://seams/laravel-framework/commands"),
        read(2, "molly://seams/laravel-framework/controllers"),
        read(3, "molly://seams/laravel-framework/nothing"),
        read(4, "molly://seams/Laravel/commands"),
        read(5, "molly://seams/a/b/c"),
        read(6, "molly://seams/"),
    ];
    assert_parity(&fixture, "resources", &requests);
    lock(&fixture.base, "10.1.0");
    assert_parity(&fixture, "resources old framework", &requests);
    std::fs::remove_file(fixture.base.join("composer.lock")).unwrap();
    assert_parity(&fixture, "resources without lock", &requests);
    let copied = copy_pack(&fixture, COMMANDS, &fixture.base, COMMANDS);
    write(
        &copied.join("examples/good.pest.stub"),
        "<?php\n// edited\n",
    );
    lock(&fixture.base, "13.0.0");
    assert_parity(&fixture, "resources with override", &requests);
}

#[test]
fn validate_matches_php() {
    let Some(fixture) = fixture() else { return };
    let ws = override_workspace(&fixture);
    let w = path_text(&ws);
    let seed = |ws: &Path| {
        write(&ws.join("app/Big.php"), "x".repeat(65_537));
        std::fs::create_dir_all(ws.join("app/Dir")).unwrap();
        std::os::unix::fs::symlink(ws.join("routes"), ws.join("app/Link")).unwrap();
        write(&ws.join("app/.hidden.php"), "<?php\n");
    };
    seed(&ws);

    // First learn what the Rust server renders, then store that file so PHP reports "unchanged".
    let mut contracts: Vec<(String, String, Value)> = Vec::new();
    // The controllers override in this workspace is incomplete on purpose, so valid-pack cases use a copy of it.
    let mut add = |label: &str, seam: &str, contract: Value| {
        let seam = if seam == CONTROLLERS && label != "incomplete override" {
            "acme/widgets"
        } else {
            seam
        };
        contracts.push((label.to_owned(), seam.to_owned(), contract));
    };
    add("commands", COMMANDS, commands_contract());
    add("controllers", CONTROLLERS, controllers_contract());
    add(
        "console pack under another ID",
        "acme/console",
        commands_contract(),
    );
    add(
        "commented template",
        "acme/commented",
        controllers_contract(),
    );
    add(
        "float status",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"][0]["expected"]["status"] = json!(200.0)
        }),
    );
    add(
        "planned target",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["path"] = json!("app/Http/Controllers/NewController.php");
            c["target_state"] = json!("planned");
            c["production_paths"] =
                json!(["app/Http/Controllers/NewController.php", "routes/web.php"]);
        }),
    );
    add(
        "existing target missing",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["path"] = json!("app/Http/Controllers/NewController.php");
            c["production_paths"] =
                json!(["app/Http/Controllers/NewController.php", "routes/web.php"]);
        }),
    );
    add(
        "target outside scope",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] = json!(["routes/web.php"])
        }),
    );
    add(
        "control path outside scope",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["negative_control"]["path"] = json!("app/Http/Controllers/Other.php")
        }),
    );
    add(
        "control changes nothing",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["negative_control"]["replace"] = json!("ping")
        }),
    );
    add(
        "control names no case",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["negative_control"]["case_id"] = json!("zzz")
        }),
    );
    add(
        "duplicate case ids",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"][1]["id"] = json!("pong")
        }),
    );
    add(
        "missing required field",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c.as_object_mut().unwrap().remove("symbol");
        }),
    );
    add(
        "wrong type",
        CONTROLLERS,
        with(controllers_contract(), |c| c["name"] = json!(5)),
    );
    add(
        "name too long",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["name"] = json!("n".repeat(121))
        }),
    );
    add(
        "bad pattern",
        CONTROLLERS,
        with(controllers_contract(), |c| c["path"] = json!("src/Foo.php")),
    );
    add(
        "bad enum",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["target_state"] = json!("later")
        }),
    );
    add(
        "bad const",
        CONTROLLERS,
        with(controllers_contract(), |c| c["schema_version"] = json!(2)),
    );
    add(
        "extra property",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["zeta"] = json!(1);
            c["alpha"] = json!(2);
        }),
    );
    add(
        "empty cases",
        CONTROLLERS,
        with(controllers_contract(), |c| c["cases"] = json!([])),
    );
    add(
        "too many cases",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"] = json!((0..31).map(|n| {
            json!({"id": format!("c{n}"), "description": "d", "method": "GET", "uri": "/", "input": {}, "expected": {"status": 200, "json": {"a": 1}}, "before": {"status": 404}})
        }).collect::<Vec<_>>());
        }),
    );
    add(
        "bad case field",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"][1]["method"] = json!("TRACE")
        }),
    );
    add(
        "bad status",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"][0]["expected"]["status"] = json!(700)
        }),
    );
    add(
        "empty expected json",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"][0]["expected"]["json"] = json!({})
        }),
    );
    add(
        "before status too high",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"][0]["before"]["status"] = json!(500)
        }),
    );
    add(
        "duplicate production paths",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] = json!(["routes/web.php", "routes/web.php"])
        }),
    );
    add(
        "fixtures not empty",
        CONTROLLERS,
        with(controllers_contract(), |c| c["fixtures"] = json!([1])),
    );
    add(
        "accepted state not empty",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["accepted_state"] = json!({"a": 1})
        }),
    );
    add(
        "accepted state is a list",
        CONTROLLERS,
        with(controllers_contract(), |c| c["accepted_state"] = json!([])),
    );
    add(
        "input is a list",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["cases"][0]["input"] = json!([1])
        }),
    );
    add(
        "bad verification path",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["verification_path"] = json!("never")
        }),
    );
    add(
        "good verification path",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["verification_path"] = json!("baseline_red")
        }),
    );
    add(
        "console bad command",
        COMMANDS,
        with(commands_contract(), |c| {
            c["cases"][0]["command"] = json!("Bad Command")
        }),
    );
    add(
        "console bad argument type",
        COMMANDS,
        with(commands_contract(), |c| {
            c["cases"][0]["arguments"] = json!({"a": 1.5})
        }),
    );
    add(
        "console argument null",
        COMMANDS,
        with(commands_contract(), |c| {
            c["cases"][0]["arguments"] = json!({"a": null})
        }),
    );
    add(
        "console empty output",
        COMMANDS,
        with(commands_contract(), |c| {
            c["cases"][0]["expected"]["output"] = json!("")
        }),
    );
    add(
        "console exit out of range",
        COMMANDS,
        with(commands_contract(), |c| {
            c["cases"][0]["expected"]["exit"] = json!(256)
        }),
    );
    add(
        "console float exit",
        COMMANDS,
        with(commands_contract(), |c| {
            c["cases"][0]["expected"]["exit"] = json!(1.0)
        }),
    );
    add(
        "console unicode",
        COMMANDS,
        with(commands_contract(), |c| {
            c["cases"][0]["expected"]["output"] = json!("Bereit \u{e9} \u{2028} /x")
        }),
    );
    add(
        "production hidden segment",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] = json!(["app/.hidden.php", "routes/web.php"]);
        }),
    );
    add(
        "production traversal",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] = json!([
                "app/../routes/web.php",
                "app/Http/Controllers/PingController.php"
            ]);
        }),
    );
    add(
        "production directory",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] = json!(["app/Dir", "app/Http/Controllers/PingController.php"]);
        }),
    );
    add(
        "production symlink",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] = json!([
                "app/Link/web.php",
                "app/Http/Controllers/PingController.php"
            ]);
        }),
    );
    add(
        "production file too large",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] =
                json!(["app/Big.php", "app/Http/Controllers/PingController.php"]);
        }),
    );
    add(
        "too many production files",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["production_paths"] =
                json!((0..9).map(|n| format!("app/F{n}.php")).collect::<Vec<_>>());
        }),
    );
    add(
        "test path through directory",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["test_path"] = json!("tests/Feature/Ping/Test.php")
        }),
    );
    add(
        "test path bad pattern",
        CONTROLLERS,
        with(controllers_contract(), |c| {
            c["test_path"] = json!("tests/Unit/PingTest.php")
        }),
    );
    add("not an object", CONTROLLERS, json!([1, 2]));
    add("empty", CONTROLLERS, json!({}));
    add("unknown pack", "acme/nothing", controllers_contract());
    add("grpc adapter", "acme/grpc", controllers_contract());
    add("two placeholders", "acme/twocases", controllers_contract());
    add("php in template", "acme/phpcode", controllers_contract());
    add(
        "pack requires more",
        "acme/stricter",
        controllers_contract(),
    );
    add(
        "pack requires more, supplied",
        "acme/stricter",
        with(controllers_contract(), |c| c["owner"] = json!("abc")),
    );
    add(
        "pack weak, core still applies",
        "acme/weak",
        with(controllers_contract(), |c| c["name"] = json!(5)),
    );
    add("incomplete override", CONTROLLERS, controllers_contract());
    add(
        "version out of range",
        "acme/oldrange",
        controllers_contract(),
    );
    add("livewire range", "acme/livewire", controllers_contract());

    // A schema keyword the Rust checker does not evaluate fails closed instead of passing.
    let unusual = rust_lines(
        &fixture,
        &[read_op(
            1,
            json!({"operation": "validate", "workspace": w, "seam": "acme/unusual", "contract": controllers_contract()}),
        )],
    );
    assert!(
        unusual[0].contains("SEAM_OPERATION_UNAVAILABLE") && unusual[0].contains("oneOf"),
        "{}",
        unusual[0]
    );

    let mut requests: Vec<Value> = contracts
        .iter()
        .enumerate()
        .map(|(index, (_, seam, contract))| read_op(index as i64 + 1, json!({"operation": "validate", "workspace": w, "seam": seam, "contract": contract})))
        .collect();
    let count = requests.len() as i64;
    requests.push(read_op(
        count + 1,
        json!({"operation": "validate", "workspace": w, "seam": COMMANDS}),
    ));
    requests.push(read_op(
        count + 2,
        json!({"operation": "validate", "workspace": w, "seam": COMMANDS, "contract": "text"}),
    ));
    requests.push(read_op(count + 3, json!({"operation": "validate", "workspace": path_text(&fixture.root.join("missing")), "seam": COMMANDS, "contract": commands_contract()})));
    requests.push(call(count + 4, "molly_seam", json!({"operation": "validate", "workspace": w, "seam": COMMANDS, "contract": commands_contract()})));
    let lines = assert_parity(&fixture, "validate", &requests);
    assert_reaches(
        &lines,
        &[
            "CONTRACT_INCOMPLETE",
            "TARGET_UNRESOLVED",
            "PATH_INVALID",
            "FILE_TOO_LARGE",
            "FILES_INVALID",
            "HANDLER_UNAVAILABLE",
            "INSTRUCTION_PACK_INVALID",
            "INPUT_INVALID",
            "WORKSPACE_INVALID",
            "valid\\\":true",
            "baseline_contents",
            "change\\\":\\\"create",
            "The required properties (symbol) are missing",
            "must match the type: string",
            "Additional object properties are not allowed: zeta, alpha",
            "Array should have at least 1 items, 0 found",
            "Array should have at most 30 items, 31 found",
            "The data should match one item from enum",
            "The data must match the const value",
            "The string should match pattern",
            "Maximum string length is 120, found 121",
            "Number must be lower than or equal to 599",
            "Array should have at most 0 items, 1 found",
            "Array must have unique items",
            "Object must have at least 1 properties, 0 found",
        ],
    );

    // A stored test file with the same bytes reports `unchanged`; different bytes report `conflict`.
    let preview: Value = serde_json::from_str(&lines[0]).unwrap();
    let rendered = preview["result"]["structuredContent"]["preview"]["contents"]
        .as_str()
        .expect("contents")
        .to_owned();
    write(&ws.join("tests/Feature/ReadinessTest.php"), &rendered);
    write(&ws.join("tests/Feature/PingTest.php"), "<?php\n// other\n");
    let again = vec![
        read_op(
            1,
            json!({"operation": "validate", "workspace": w, "seam": COMMANDS, "contract": commands_contract()}),
        ),
        read_op(
            2,
            json!({"operation": "validate", "workspace": w, "seam": "acme/widgets", "contract": controllers_contract()}),
        ),
    ];
    let lines = assert_parity(&fixture, "validate with stored tests", &again);
    assert!(lines[0].contains("unchanged"), "{}", lines[0]);
    assert!(lines[1].contains("conflict"), "{}", lines[1]);
    write(&ws.join("tests/Feature/PingTest.php"), "x".repeat(65_537));
    assert_parity(&fixture, "validate with a large test", &again);
}

#[test]
fn coverage_matches_php() {
    let Some(fixture) = fixture() else { return };
    let catalogue: Value = serde_json::from_str(
        &std::fs::read_to_string(fixture.repo.join("resources/seams/catalogue.json")).unwrap(),
    )
    .unwrap();
    let coverage: Value = serde_json::from_str(
        &std::fs::read_to_string(fixture.repo.join("resources/seams/coverage.json")).unwrap(),
    )
    .unwrap();
    let seams: Vec<String> = catalogue["seams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["source_guide_id"].as_str().unwrap().to_owned())
        .collect();
    let families: Vec<String> = coverage["families"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    let mut requests = vec![
        read_op(1, json!({"operation": "coverage"})),
        read_op(2, json!({"operation": "coverage", "seam": "nope"})),
        read_op(3, json!({"operation": "coverage", "family": "nope"})),
        read_op(
            4,
            json!({"operation": "coverage", "seam": "MME-6444", "family": "tooling-operations-providers"}),
        ),
        read_op(5, json!({"operation": "coverage", "seam": ""})),
        read_op(6, json!({"operation": "coverage", "family": ""})),
        read_op(7, json!({"operation": "coverage", "seam": 5})),
        read_op(
            8,
            json!({"operation": "coverage", "workspace": "/tmp", "seam": "MME-6444"}),
        ),
        call(9, "molly_seam", json!({"operation": "coverage"})),
        call(
            10,
            "molly_seam",
            json!({"operation": "coverage", "seam": "MME-6444"}),
        ),
    ];
    let mut id = 100;
    for family in &families {
        id += 1;
        requests.push(read_op(
            id,
            json!({"operation": "coverage", "family": family}),
        ));
    }
    for seam in &seams {
        id += 1;
        requests.push(read_op(id, json!({"operation": "coverage", "seam": seam})));
    }
    let lines = assert_parity(&fixture, "coverage", &requests);
    assert!(lines.len() > 160);
}

#[test]
fn bundled_pack_files_are_served_unchanged() {
    // The Rust answer needs no PHP: every bundled pack must inspect against a matching lock.
    let Some(fixture) = fixture() else { return };
    let ws = workspace(&fixture, "bundled", "v13.2.0");
    for seam in [COMMANDS, CONTROLLERS] {
        let lines = rust_lines(
            &fixture,
            &[read_op(
                1,
                json!({"operation": "inspect", "workspace": path_text(&ws), "seam": seam}),
            )],
        );
        let answer: Value = serde_json::from_str(&lines[0]).unwrap();
        let structured = &answer["result"]["structuredContent"];
        assert_eq!(structured["source"], "package");
        assert_eq!(structured["local_changes"], json!([]));
        assert_eq!(structured["manifest"]["seam_id"], seam);
    }
}
