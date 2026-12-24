//! A corpus of valid and invalid instruction packs, schemas, PHP sources and workspaces, run through
//! Molly's PHP classes (`tests/php_oracle.php`) and through this crate. Both sides must give the
//! same answer: the same `ok` document or the same `SeamError` code and fields.
//!
//! Documents compare as the bytes `molly:seam --json` would print. A schema's error messages come
//! from Opis in PHP and from the `jsonschema` crate here, so schema cases compare the accept or
//! reject decision and the error code instead of the message text. When PHP or the Testbench
//! skeleton is missing, the test says so and passes without comparing.

#![allow(clippy::result_large_err)]

use std::path::{Path, PathBuf};
use std::process::Command;

use molly_seams::{SeamError, declaration_span, graph_read, packs, schema, value};
use serde_json::{Value, json};

const COMMANDS: &str = "laravel-framework/commands";
const SCHEMA_DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// Environment variables that would send PHP to somebody else's database.
const LEAKED_ENV: [&str; 14] = [
    "DB_CONNECTION",
    "DB_DATABASE",
    "DB_HOST",
    "DB_PASSWORD",
    "DB_PORT",
    "DB_USERNAME",
    "DB_URL",
    "SLACK_DB_CONNECTION",
    "SLACK_DB_DATABASE",
    "SLACK_DB_HOST",
    "SLACK_DB_PASSWORD",
    "SLACK_DB_PORT",
    "SLACK_DB_USERNAME",
    "SLACK_DB_URL",
];

fn repo() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

fn oracle_available(repo: &Path) -> Result<(), String> {
    if !repo.join("vendor/autoload.php").is_file() {
        return Err("vendor/autoload.php is missing; run composer install".to_owned());
    }
    match Command::new("php").arg("-v").output() {
        Ok(output) if output.status.success() => Ok(()),
        _ => Err("php is not on PATH".to_owned()),
    }
}

/// One case: its name, the op for PHP and Rust, and how the two answers compare.
struct Case {
    name: String,
    op: Value,
    /// Compare the whole document. When false, only ok versus error, the error code, and for
    /// schema cases whether the validation errors are empty.
    exact: bool,
}

struct Corpus {
    root: PathBuf,
    cases: Vec<Case>,
    count: usize,
}

fn write(path: &Path, contents: impl AsRef<[u8]>) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, contents).expect("write");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("mkdir");
    for entry in std::fs::read_dir(from).expect("read_dir") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

fn edit_json(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut document: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("JSON");
    change(&mut document);
    write(
        path,
        serde_json::to_string_pretty(&document).expect("encode"),
    );
}

fn lock(laravel: &str) -> String {
    json!({"packages": [{"name": "laravel/framework", "version": laravel}], "packages-dev": []})
        .to_string()
}

impl Corpus {
    fn workspace(&mut self, lock: Option<&str>) -> PathBuf {
        self.count += 1;
        let path = self.root.join(format!("ws-{}", self.count));
        std::fs::create_dir_all(&path).expect("mkdir");
        if let Some(lock) = lock {
            write(&path.join("composer.lock"), lock);
        }
        path
    }

    fn add(&mut self, name: &str, op: Value, exact: bool) {
        self.cases.push(Case {
            name: name.to_owned(),
            op,
            exact,
        });
    }

    fn inspect(&mut self, name: &str, workspace: &Path, id: &str, check: bool) {
        self.add(
            name,
            json!({"op": "inspect", "workspace": workspace, "id": id, "check_package": check}),
            true,
        );
    }

    /// A workspace holding an application copy of the commands pack, changed by `change`.
    fn pack(&mut self, name: &str, change: impl FnOnce(&Path)) {
        let workspace = self.workspace(Some(&lock("v13.1.0")));
        let pack = workspace.join("resources/molly/seams").join(COMMANDS);
        copy_dir(&repo().join("resources/seams/packs").join(COMMANDS), &pack);
        change(&pack);
        self.inspect(&format!("pack: {name}"), &workspace, COMMANDS, true);
        self.add(
            &format!("compare: {name}"),
            json!({"op": "compare", "workspace": workspace, "id": COMMANDS}),
            true,
        );
    }

    fn manifest(&mut self, name: &str, change: impl FnOnce(&mut Value)) {
        self.pack(&format!("manifest {name}"), |pack| {
            edit_json(&pack.join("manifest.json"), change);
        });
    }

    fn plan(&mut self, name: &str, change: impl FnOnce(&mut Value)) {
        self.pack(&format!("plan {name}"), |pack| {
            edit_json(&pack.join("plan.json"), change);
        });
    }

    /// A pack whose input schema is `text`. Opis and the `jsonschema` crate word an unusable
    /// schema differently, so these compare the outcome and the code and not the message.
    fn schema_file(&mut self, name: &str, text: &str) {
        let text = text.to_owned();
        self.pack(&format!("input.schema.json {name}"), move |pack| {
            write(&pack.join("input.schema.json"), text);
        });
        let last = self.cases.len() - 1;
        self.cases[last - 1].exact = false;
        self.cases[last].exact = false;
    }

    fn validate(&mut self, name: &str, input: &str, schema: &str) {
        self.add(
            &format!("schema: {name}"),
            json!({"op": "schema", "input": input, "schema": schema}),
            false,
        );
    }

    fn span(&mut self, name: &str, source: &str, symbol: &str) {
        self.add(
            &format!("span: {name}"),
            json!({"op": "span", "source": source, "symbol": symbol}),
            true,
        );
    }
}

fn build_packs(corpus: &mut Corpus) {
    corpus.pack("unchanged", |_| {});
    corpus.pack("instructions edited", |pack| {
        write(
            &pack.join("instructions.md"),
            "Edited by the application.\n",
        );
    });
    corpus.pack("publication removed", |pack| {
        std::fs::remove_file(pack.join("publication.json")).expect("remove");
    });
    corpus.pack("publication malformed", |pack| {
        write(&pack.join("publication.json"), "{");
    });
    for file in [
        "manifest.json",
        "instructions.md",
        "input.schema.json",
        "plan.json",
        "examples/good.pest.stub",
        "examples/bad.pest.stub",
        "templates/feature.pest.stub",
    ] {
        corpus.pack(&format!("{file} missing"), |pack| {
            std::fs::remove_file(pack.join(file)).expect("remove");
        });
    }
    corpus.pack("instructions over the byte limit", |pack| {
        write(&pack.join("instructions.md"), "a".repeat(262_145));
    });
    corpus.pack("instructions not UTF-8", |pack| {
        write(&pack.join("instructions.md"), [0xff, 0xfe, 0x41]);
    });
    corpus.pack("example is a directory", |pack| {
        std::fs::remove_file(pack.join("examples/good.pest.stub")).expect("remove");
        std::fs::create_dir(pack.join("examples/good.pest.stub")).expect("mkdir");
    });
    corpus.pack("example is a symbolic link", |pack| {
        std::fs::remove_file(pack.join("examples/good.pest.stub")).expect("remove");
        std::os::unix::fs::symlink(
            pack.join("instructions.md"),
            pack.join("examples/good.pest.stub"),
        )
        .expect("symlink");
    });
    corpus.pack("manifest is a symbolic link", |pack| {
        let real = pack.join("manifest.real");
        std::fs::rename(pack.join("manifest.json"), &real).expect("rename");
        std::os::unix::fs::symlink(&real, pack.join("manifest.json")).expect("symlink");
    });

    corpus.pack("manifest malformed JSON", |pack| {
        write(&pack.join("manifest.json"), "{\"a\":")
    });
    corpus.pack("manifest is a list", |pack| {
        write(&pack.join("manifest.json"), "[1,2]")
    });
    corpus.pack("manifest is an empty object", |pack| {
        write(&pack.join("manifest.json"), "{}")
    });
    corpus.pack("manifest is a scalar", |pack| {
        write(&pack.join("manifest.json"), "42")
    });
    corpus.pack("manifest nested too deep", |pack| {
        write(
            &pack.join("manifest.json"),
            format!("{{\"a\":{}1{}}}", "[".repeat(70), "]".repeat(70)),
        );
    });
    corpus.manifest("schema_version 2", |m| m["schema_version"] = json!(2));
    corpus.manifest("schema_version string", |m| {
        m["schema_version"] = json!("1")
    });
    corpus.manifest("schema_version float", |m| m["schema_version"] = json!(1.0));
    corpus.manifest("schema_version missing", |m| {
        m.as_object_mut().expect("object").remove("schema_version");
    });
    corpus.manifest("seam_id other", |m| {
        m["seam_id"] = json!("laravel-framework/controllers")
    });
    corpus.manifest("seam_id missing", |m| {
        m.as_object_mut().expect("object").remove("seam_id");
    });
    corpus.manifest("pack_version two parts", |m| {
        m["pack_version"] = json!("1.0")
    });
    corpus.manifest("pack_version trailing newline", |m| {
        m["pack_version"] = json!("1.0.0\n")
    });
    corpus.manifest("pack_version int", |m| m["pack_version"] = json!(1));
    corpus.manifest("template_version int", |m| m["template_version"] = json!(1));
    corpus.manifest("package extra key", |m| m["package"]["extra"] = json!("x"));
    corpus.manifest("package name int", |m| m["package"]["name"] = json!(7));
    corpus.manifest("package missing", |m| {
        m.as_object_mut().expect("object").remove("package");
    });
    corpus.manifest("package versions invalid constraint", |m| {
        m["package"]["versions"] = json!("not a constraint");
    });
    corpus.manifest("package versions narrower", |m| {
        m["package"]["versions"] = json!("^11.0")
    });
    corpus.manifest("package name not locked", |m| {
        m["package"]["name"] = json!("acme/nothing")
    });
    corpus.manifest("source_guide_id bad", |m| {
        m["source_guide_id"] = json!("MME-x")
    });
    corpus.manifest("guide_url http", |m| {
        m["guide_url"] = json!("http://linear.app/x")
    });
    corpus.manifest("guide_url not a URL", |m| m["guide_url"] = json!("linear"));
    corpus.manifest("guide_url ftp", |m| {
        m["guide_url"] = json!("ftp://example.com/x")
    });
    corpus.manifest("tickets extra key", |m| {
        m["tickets"]["other"] = json!("MME-1")
    });
    corpus.manifest("tickets value bad", |m| {
        m["tickets"]["parent"] = json!("nope")
    });
    corpus.manifest("tickets missing key", |m| {
        m["tickets"]
            .as_object_mut()
            .expect("object")
            .remove("parent");
    });
    corpus.manifest("layer missing", |m| {
        m.as_object_mut().expect("object").remove("layer");
    });
    corpus.manifest("adapter missing", |m| {
        m.as_object_mut().expect("object").remove("adapter");
    });
    corpus.manifest("adapter unknown", |m| m["adapter"] = json!("telepathy"));
    corpus.manifest("capabilities empty", |m| m["capabilities"] = json!([]));
    corpus.manifest("capabilities has int", |m| {
        m["capabilities"] = json!(["a", 3])
    });
    corpus.manifest("capabilities string", |m| m["capabilities"] = json!("a"));
    corpus.manifest("files reordered", |m| {
        m["files"].as_array_mut().expect("list").reverse();
    });
    corpus.manifest("files shortened", |m| {
        m["files"].as_array_mut().expect("list").pop();
    });
    corpus.manifest("files not a list", |m| m["files"] = json!({"a": 1}));
    corpus.manifest("extra top-level key", |m| m["note"] = json!("allowed"));
    corpus.manifest("unicode and slash text", |m| {
        m["layer"] = json!("é/ü 日本 \u{1F600}")
    });
    corpus.manifest("float value", |m| m["weight"] = json!(1.0));
    corpus.manifest("huge integer", |m| {
        m["weight"] = json!(12_345_678_901_234_567_890_u64)
    });

    corpus.plan("schema_version 2", |p| p["schema_version"] = json!(2));
    corpus.plan("schema_version true", |p| p["schema_version"] = json!(true));
    corpus.plan("schema_version string", |p| {
        p["schema_version"] = json!("1")
    });
    corpus.plan("schema_version float", |p| p["schema_version"] = json!(1.0));
    corpus.plan("schema_version missing", |p| {
        p.as_object_mut().expect("object").remove("schema_version");
    });
    corpus.plan("extra key", |p| p["extra"] = json!(1));
    corpus.plan("steps empty", |p| p["steps"] = json!([]));
    corpus.plan("steps not a list", |p| p["steps"] = json!("x"));
    corpus.plan("steps missing", |p| {
        p.as_object_mut().expect("object").remove("steps");
    });
    corpus.plan("step extra key", |p| p["steps"][0]["note"] = json!("x"));
    corpus.plan("step id uppercase", |p| {
        p["steps"][0]["id"] = json!("Harness")
    });
    corpus.plan("step id empty", |p| p["steps"][0]["id"] = json!(""));
    corpus.plan("step id int", |p| p["steps"][0]["id"] = json!(5));
    corpus.plan("step id duplicated", |p| {
        let id = p["steps"][0]["id"].clone();
        p["steps"][1]["id"] = id;
    });
    corpus.plan("step handler missing", |p| {
        p["steps"][0]
            .as_object_mut()
            .expect("object")
            .remove("handler");
    });
    corpus.plan("step arguments missing", |p| {
        p["steps"][0]
            .as_object_mut()
            .expect("object")
            .remove("arguments");
    });
    corpus.plan("step arguments string", |p| {
        p["steps"][0]["arguments"] = json!("x")
    });
    corpus.plan("step arguments object", |p| {
        p["steps"][0]["arguments"] = json!({"a": 1})
    });
    corpus.plan("step after missing", |p| {
        p["steps"][1]
            .as_object_mut()
            .expect("object")
            .remove("after");
    });
    corpus.plan("step after a later step", |p| {
        let last = p["steps"].as_array().expect("list").last().expect("step")["id"].clone();
        p["steps"][0]["after"] = json!([last]);
    });
    corpus.plan("step after itself", |p| {
        let id = p["steps"][1]["id"].clone();
        p["steps"][1]["after"] = json!([id]);
    });
    corpus.plan("step after int", |p| p["steps"][1]["after"] = json!([1]));
    corpus.plan("steps keyed by name", |p| {
        let first = p["steps"][0].clone();
        p["steps"] = json!({"first": first});
    });
    corpus.plan("malformed", |_| {});
    corpus.pack("plan.json malformed JSON", |pack| {
        write(&pack.join("plan.json"), "{\"steps\":")
    });

    corpus.schema_file("malformed", "{");
    corpus.schema_file("a list", "[]");
    corpus.schema_file(
        "draft-07",
        &json!({"$schema": "http://json-schema.org/draft-07/schema#", "type": "object"})
            .to_string(),
    );
    corpus.schema_file("no $schema", &json!({"type": "object"}).to_string());
    corpus.schema_file(
        "$schema int",
        &json!({"$schema": 7, "type": "object"}).to_string(),
    );
    corpus.schema_file(
        "remote $ref",
        &json!({"$schema": SCHEMA_DRAFT, "$ref": "https://example.com/schema.json"}).to_string(),
    );
    corpus.schema_file(
        "remote nested $ref",
        &json!({"$schema": SCHEMA_DRAFT, "properties": {"a": {"$ref": "http://x/y"}}}).to_string(),
    );
    corpus.schema_file(
        "$dynamicRef remote",
        &json!({"$schema": SCHEMA_DRAFT, "$dynamicRef": "other.json#x"}).to_string(),
    );
    corpus.schema_file(
        "$ref int",
        &json!({"$schema": SCHEMA_DRAFT, "$ref": 3}).to_string(),
    );
    corpus.schema_file("local $ref", &json!({"$schema": SCHEMA_DRAFT, "$defs": {"n": {"type": "string"}}, "properties": {"a": {"$ref": "#/$defs/n"}}}).to_string());
    corpus.schema_file(
        "unknown type",
        &json!({"$schema": SCHEMA_DRAFT, "type": "bogus"}).to_string(),
    );
    corpus.schema_file("properties as empty object", "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"type\":\"object\",\"properties\":{}}");
    corpus.schema_file("required empty", "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"type\":\"object\",\"required\":[]}");
    corpus.schema_file(
        "bad pattern",
        &json!({"$schema": SCHEMA_DRAFT, "properties": {"a": {"type": "string", "pattern": "("}}})
            .to_string(),
    );
    corpus.schema_file(
        "minimum as string",
        &json!({"$schema": SCHEMA_DRAFT, "properties": {"a": {"minimum": "x"}}}).to_string(),
    );
    corpus.schema_file("valid with required", &json!({"$schema": SCHEMA_DRAFT, "type": "object", "required": ["a"], "properties": {"a": {"type": "string"}}, "additionalProperties": false}).to_string());
    corpus.schema_file("valid with enum", &json!({"$schema": SCHEMA_DRAFT, "type": "object", "properties": {"a": {"enum": ["x", "y"]}}}).to_string());
}

fn build_locks(corpus: &mut Corpus) {
    let cases: [(&str, Option<String>); 14] = [
        ("no lock", None),
        ("lock not JSON", Some("{".to_owned())),
        ("lock is a list", Some("[]".to_owned())),
        ("lock without packages", Some("{}".to_owned())),
        ("lock without laravel", Some(json!({"packages": [{"name": "a/b", "version": "1.0.0"}]}).to_string())),
        ("laravel 11.9.0", Some(lock("v11.9.0"))),
        ("laravel 12.0.0", Some(lock("12.0.0"))),
        ("laravel 13.48.0", Some(lock("v13.48.0"))),
        ("laravel 14.0.0", Some(lock("v14.0.0"))),
        ("laravel dev-main", Some(lock("dev-main"))),
        ("laravel 12.x-dev", Some(lock("12.x-dev"))),
        ("laravel 13.0.0-beta.1", Some(lock("v13.0.0-beta.1"))),
        ("laravel in dev packages", Some(json!({"packages": [], "packages-dev": [{"name": "laravel/framework", "version": "v13.1.0"}]}).to_string())),
        ("laravel version empty", Some(lock(""))),
    ];
    for (name, contents) in cases {
        let workspace = corpus.workspace(contents.as_deref());
        corpus.inspect(&format!("lock: {name}"), &workspace, COMMANDS, true);
    }
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    for (name, id, check) in [
        ("bundled controllers", "laravel-framework/controllers", true),
        ("bundled without package check", COMMANDS, false),
        ("unknown pack", "laravel-framework/unknown", true),
        ("unknown package", "acme/commands", true),
        ("uppercase", "Laravel-Framework/commands", true),
        ("three segments", "a/b/c", true),
        ("no slash", "commands", true),
        ("trailing newline", "laravel-framework/commands\n", true),
        ("empty", "", true),
        ("dot segments", "../commands", true),
        ("dash edges", "-a/b", true),
        ("digits", "a1/b2-c3", true),
    ] {
        corpus.inspect(&format!("id: {name}"), &workspace, id, check);
        corpus.add(
            &format!("compare id: {name}"),
            json!({"op": "compare", "workspace": workspace, "id": id}),
            true,
        );
    }
    corpus.add(
        "list: bundled only",
        json!({"op": "list", "workspace": workspace}),
        true,
    );
    let missing = corpus.root.join("no-such-workspace");
    corpus.inspect("workspace: missing", &missing, COMMANDS, true);
    corpus.add(
        "list: missing workspace",
        json!({"op": "list", "workspace": missing}),
        true,
    );
    let file = corpus.root.join("a-file");
    write(&file, "x");
    corpus.inspect("workspace: a file", &file, COMMANDS, true);

    // An override that is a file, and one that is a symbolic link.
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    write(
        &workspace.join("resources/molly/seams").join(COMMANDS),
        "not a directory",
    );
    corpus.inspect("override is a file", &workspace, COMMANDS, true);
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    let link = workspace.join("resources/molly/seams/laravel-framework");
    std::fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");
    std::os::unix::fs::symlink(
        repo().join("resources/seams/packs/laravel-framework"),
        &link,
    )
    .expect("symlink");
    corpus.inspect(
        "override path is a symbolic link",
        &workspace,
        COMMANDS,
        true,
    );
    corpus.add(
        "list: symbolic link override",
        json!({"op": "list", "workspace": workspace}),
        true,
    );

    // A workspace whose overrides include a good copy, a broken pack and an unlisted pack.
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    let overrides = workspace.join("resources/molly/seams");
    copy_dir(
        &repo().join("resources/seams/packs").join(COMMANDS),
        &overrides.join(COMMANDS),
    );
    copy_dir(
        &repo().join("resources/seams/packs/laravel-framework/controllers"),
        &overrides.join("acme/widgets"),
    );
    edit_json(&overrides.join("acme/widgets/manifest.json"), |m| {
        m["seam_id"] = json!("acme/widgets")
    });
    copy_dir(
        &repo().join("resources/seams/packs/laravel-framework/controllers"),
        &overrides.join("acme/broken"),
    );
    write(&overrides.join("acme/broken/plan.json"), "{");
    corpus.add(
        "list: overrides",
        json!({"op": "list", "workspace": workspace}),
        true,
    );
    corpus.add(
        "graph: overrides",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
    corpus.inspect("override: acme/widgets", &workspace, "acme/widgets", true);
    corpus.inspect("override: acme/broken", &workspace, "acme/broken", true);
}

fn build_schemas(corpus: &mut Corpus) {
    let object = |extra: Value| {
        let mut schema = json!({"$schema": SCHEMA_DRAFT, "type": "object"});
        for (key, value) in extra.as_object().expect("object") {
            schema[key] = value.clone();
        }
        schema.to_string()
    };
    let cases: Vec<(&str, &str, String)> = vec![
        ("empty input and empty schema", "{}", object(json!({}))),
        ("required present", r#"{"a":1}"#, object(json!({"required": ["a"]}))),
        ("required missing", "{}", object(json!({"required": ["a"]}))),
        ("empty list for an object", "[]", object(json!({"required": ["a"]}))),
        ("list for an object", "[1]", object(json!({}))),
        ("scalar for an object", "3", object(json!({}))),
        ("null for an object", "null", object(json!({}))),
        ("additional property refused", r#"{"a":1,"b":2}"#, object(json!({"properties": {"a": {}}, "additionalProperties": false}))),
        ("additional property allowed", r#"{"a":1,"b":2}"#, object(json!({"properties": {"a": {}}}))),
        ("type string ok", r#"{"a":"x"}"#, object(json!({"properties": {"a": {"type": "string"}}}))),
        ("type string wrong", r#"{"a":1}"#, object(json!({"properties": {"a": {"type": "string"}}}))),
        ("type integer given 1.0", r#"{"a":1.0}"#, object(json!({"properties": {"a": {"type": "integer"}}}))),
        ("type integer given 1.5", r#"{"a":1.5}"#, object(json!({"properties": {"a": {"type": "integer"}}}))),
        ("type number", r#"{"a":1.5}"#, object(json!({"properties": {"a": {"type": "number"}}}))),
        ("type boolean wrong", r#"{"a":"true"}"#, object(json!({"properties": {"a": {"type": "boolean"}}}))),
        ("enum ok", r#"{"a":"x"}"#, object(json!({"properties": {"a": {"enum": ["x", "y"]}}}))),
        ("enum wrong", r#"{"a":"z"}"#, object(json!({"properties": {"a": {"enum": ["x", "y"]}}}))),
        ("const wrong", r#"{"a":2}"#, object(json!({"properties": {"a": {"const": 1}}}))),
        ("pattern ok", r#"{"a":"ab1"}"#, object(json!({"properties": {"a": {"pattern": "^[a-z]+[0-9]$"}}}))),
        ("pattern wrong", r#"{"a":"AB1"}"#, object(json!({"properties": {"a": {"pattern": "^[a-z]+[0-9]$"}}}))),
        ("minLength wrong", r#"{"a":""}"#, object(json!({"properties": {"a": {"minLength": 1}}}))),
        ("maxLength unicode", r#"{"a":"日本語"}"#, object(json!({"properties": {"a": {"maxLength": 3}}}))),
        ("maxLength unicode over", r#"{"a":"日本語x"}"#, object(json!({"properties": {"a": {"maxLength": 3}}}))),
        ("minimum wrong", r#"{"a":0}"#, object(json!({"properties": {"a": {"minimum": 1}}}))),
        ("exclusiveMaximum wrong", r#"{"a":5}"#, object(json!({"properties": {"a": {"exclusiveMaximum": 5}}}))),
        ("multipleOf wrong", r#"{"a":7}"#, object(json!({"properties": {"a": {"multipleOf": 2}}}))),
        ("array items ok", r#"{"a":["x","y"]}"#, object(json!({"properties": {"a": {"type": "array", "items": {"type": "string"}}}}))),
        ("array items wrong", r#"{"a":["x",2]}"#, object(json!({"properties": {"a": {"type": "array", "items": {"type": "string"}}}}))),
        ("array minItems wrong", r#"{"a":[]}"#, object(json!({"properties": {"a": {"type": "array", "minItems": 1}}}))),
        ("array uniqueItems wrong", r#"{"a":[1,1]}"#, object(json!({"properties": {"a": {"type": "array", "uniqueItems": true}}}))),
        ("empty array where an object is declared", r#"{"a":[]}"#, object(json!({"properties": {"a": {"type": "object", "required": ["x"]}}}))),
        ("empty object where an array is declared", r#"{"a":{}}"#, object(json!({"properties": {"a": {"type": "array"}}}))),
        ("nested object", r#"{"a":{"b":{"c":1}}}"#, object(json!({"properties": {"a": {"type": "object", "properties": {"b": {"type": "object", "required": ["d"]}}}}}))),
        ("list of objects", r#"{"a":[{"b":1},{}]}"#, object(json!({"properties": {"a": {"type": "array", "items": {"type": "object", "required": ["b"]}}}}))),
        ("oneOf", r#"{"a":1}"#, object(json!({"properties": {"a": {"oneOf": [{"type": "integer"}, {"type": "number"}]}}}))),
        ("anyOf", r#"{"a":"x"}"#, object(json!({"properties": {"a": {"anyOf": [{"type": "integer"}, {"type": "string"}]}}}))),
        ("allOf wrong", r#"{"a":"x"}"#, object(json!({"properties": {"a": {"allOf": [{"type": "string"}, {"minLength": 3}]}}}))),
        ("not", r#"{"a":1}"#, object(json!({"properties": {"a": {"not": {"type": "integer"}}}}))),
        ("if then else", r#"{"a":1,"b":"x"}"#, object(json!({"if": {"properties": {"a": {"const": 1}}}, "then": {"required": ["c"]}, "else": {}}))),
        ("dependentRequired", r#"{"a":1}"#, object(json!({"dependentRequired": {"a": ["b"]}}))),
        ("propertyNames", r#"{"Ab":1}"#, object(json!({"propertyNames": {"pattern": "^[a-z]+$"}}))),
        ("patternProperties", r#"{"x1":"s"}"#, object(json!({"patternProperties": {"^x": {"type": "integer"}}}))),
        ("local $ref ok", r#"{"a":"s"}"#, object(json!({"$defs": {"n": {"type": "string"}}, "properties": {"a": {"$ref": "#/$defs/n"}}}))),
        ("local $ref wrong", r#"{"a":1}"#, object(json!({"$defs": {"n": {"type": "string"}}, "properties": {"a": {"$ref": "#/$defs/n"}}}))),
        ("remote $ref", "{}", object(json!({"$ref": "https://example.com/s.json"}))),
        ("remote $ref in a property", "{}", object(json!({"properties": {"a": {"$ref": "other.json"}}}))),
        ("$recursiveRef remote", "{}", object(json!({"$recursiveRef": "x"}))),
        ("draft-07", "{}", json!({"$schema": "http://json-schema.org/draft-07/schema#", "type": "object"}).to_string()),
        ("no $schema", "{}", json!({"type": "object"}).to_string()),
        ("unknown type", "{}", object(json!({"type": "bogus"}))),
        ("numeric string keys", r#"{"0":"a","1":"b"}"#, object(json!({"type": "object"}))),
        ("numeric string keys as an array", r#"{"0":"a","1":"b"}"#, object(json!({"type": "array"}))),
        ("empty key", r#"{"":1}"#, object(json!({"properties": {"": {"type": "string"}}}))),
        ("big integer", "{\"a\":12345678901234567890}", object(json!({"properties": {"a": {"type": "integer"}}}))),
        ("unicode", r#"{"é":"日本"}"#, object(json!({"required": ["é"]}))),
        ("empty properties object", "{}", "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"type\":\"object\",\"properties\":{}}".to_owned()),
        ("properties as a list", "{}", object(json!({"properties": []}))),
        ("required as a string", "{}", object(json!({"required": "a"}))),
        ("bad regex", "{\"a\":\"x\"}", object(json!({"properties": {"a": {"pattern": "("}}}))),
        ("format email ignored", r#"{"a":"nope"}"#, object(json!({"properties": {"a": {"format": "email"}}}))),
        ("contentMediaType ignored", r#"{"a":"x"}"#, object(json!({"properties": {"a": {"contentMediaType": "application/json"}}}))),
    ];
    for (name, input, schema) in cases {
        corpus.validate(name, input, &schema);
    }
}

fn build_spans(corpus: &mut Corpus) {
    let cases: [(&str, &str, &str); 24] = [
        ("class", "<?php\nclass Ready\n{\n}\n", "Ready"),
        (
            "namespaced class",
            "<?php\nnamespace App\\Http;\n\nfinal class Ready\n{\n    public function __invoke()\n    {\n        return 1;\n    }\n}\n",
            "App\\Http\\Ready",
        ),
        (
            "leading backslash symbol",
            "<?php\nnamespace App;\nclass Ready {}\n",
            "\\App\\Ready",
        ),
        (
            "case-insensitive name",
            "<?php\nnamespace App;\nclass Ready {}\n",
            "app\\READY",
        ),
        (
            "interface trait enum",
            "<?php\ninterface Shape {}\ntrait Named\n{\n}\nenum Suit: string\n{\n    case Hearts = 'H';\n}\n",
            "Suit",
        ),
        (
            "trait",
            "<?php\ninterface Shape {}\ntrait Named\n{\n}\n",
            "Named",
        ),
        (
            "class constant",
            "<?php\nnamespace App;\n$name = Ready::class;\n",
            "App\\Ready",
        ),
        (
            "anonymous class",
            "<?php\nnamespace App;\n$o = new class { };\n$p = new readonly class { };\n",
            "App\\Ready",
        ),
        (
            "class_alias and eval",
            "<?php\nnamespace App;\nclass_alias(Base::class, 'App\\\\Ready');\neval('class Late {}');\n",
            "App\\Ready",
        ),
        (
            "duplicate",
            "<?php\nif (PHP_OS === 'Linux') {\n    class Ready {}\n} else {\n    class Ready {}\n}\n",
            "Ready",
        ),
        (
            "unterminated",
            "<?php\nclass Ready\n{\n    public function x() {\n",
            "Ready",
        ),
        (
            "braces in strings",
            "<?php\nclass Ready\n{\n    public $a = '}';\n    public $b = \"{\";\n}\n",
            "Ready",
        ),
        (
            "braces in comments",
            "<?php\nclass Ready\n{\n    // }\n    /* } */\n    # }\n}\n",
            "Ready",
        ),
        (
            "interpolation",
            "<?php\nclass Ready\n{\n    public function f($x)\n    {\n        return \"{$x->a} ${x}\";\n    }\n}\n",
            "Ready",
        ),
        (
            "heredoc",
            "<?php\nclass Ready\n{\n    public $a = <<<EOT\n}\nEOT;\n}\n",
            "Ready",
        ),
        (
            "nowdoc",
            "<?php\nclass Ready\n{\n    public $a = <<<'EOT'\n{\nEOT;\n}\n",
            "Ready",
        ),
        (
            "inline html",
            "<html>\n<?php class Ready {} ?>\n</html>\n",
            "Ready",
        ),
        (
            "two namespaces",
            "<?php\nnamespace A;\nclass Ready {}\nnamespace B;\nclass Ready {}\n",
            "B\\Ready",
        ),
        (
            "namespace braces",
            "<?php\nnamespace A {\n    class Ready {}\n}\n",
            "A\\Ready",
        ),
        ("CRLF lines", "<?php\r\nclass Ready\r\n{\r\n}\r\n", "Ready"),
        (
            "attribute before class",
            "<?php\n#[Attr]\nclass Ready\n{\n}\n",
            "Ready",
        ),
        (
            "abstract and final",
            "<?php\nabstract class Ready\n{\n}\n",
            "Ready",
        ),
        ("empty file", "", "Ready"),
        (
            "symbol with other case in namespace",
            "<?php\nnamespace App\\Models;\nclass User {}\n",
            "App\\Models\\user",
        ),
    ];
    for (name, source, symbol) in cases {
        corpus.span(name, source, symbol);
    }
}

fn build_graphs(corpus: &mut Corpus) {
    let repo = repo();
    corpus.add(
        "graph: repository",
        json!({"op": "graph", "workspace": repo}),
        true,
    );
    let workspace = corpus.workspace(None);
    corpus.add(
        "graph: no composer.lock",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
    let workspace = corpus.workspace(Some(&lock("v11.0.0")));
    corpus.add(
        "graph: unsupported Laravel",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
    let workspace = corpus.workspace(Some("{"));
    corpus.add(
        "graph: lock not JSON",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
    let missing = corpus.root.join("no-such-workspace");
    corpus.add(
        "graph: missing workspace",
        json!({"op": "graph", "workspace": missing}),
        true,
    );
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    let pack = workspace.join("resources/molly/seams").join(COMMANDS);
    copy_dir(&repo.join("resources/seams/packs").join(COMMANDS), &pack);
    write(&pack.join("instructions.md"), "Local edit.\n");
    corpus.add(
        "graph: edited pack",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    let pack = workspace.join("resources/molly/seams").join(COMMANDS);
    copy_dir(&repo.join("resources/seams/packs").join(COMMANDS), &pack);
    edit_json(&pack.join("plan.json"), |p| {
        p["steps"].as_array_mut().expect("list").pop();
    });
    corpus.add(
        "graph: pack missing a required step",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    let pack = workspace.join("resources/molly/seams").join(COMMANDS);
    copy_dir(&repo.join("resources/seams/packs").join(COMMANDS), &pack);
    write(
        &pack.join("templates/feature.pest.stub"),
        "<?php\n\necho 'setup';\n{{cases}}\n",
    );
    corpus.add(
        "graph: template with PHP code",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
    let workspace = corpus.workspace(Some(&lock("v13.1.0")));
    let pack = workspace.join("resources/molly/seams").join(COMMANDS);
    copy_dir(&repo.join("resources/seams/packs").join(COMMANDS), &pack);
    write(
        &pack.join("templates/feature.pest.stub"),
        "<?php\n// no placeholder\n",
    );
    corpus.add(
        "graph: template without a placeholder",
        json!({"op": "graph", "workspace": workspace}),
        true,
    );
}

/// The Rust side of one case: `{"ok": ...}` or `{"error": ...}` as a `Value`, and whether it was a
/// schema decision that only compares as empty or not.
fn rust(case: &Value, package_root: &Path) -> Result<Value, SeamError> {
    let text = |key: &str| case[key].as_str().expect("string").to_owned();
    match case["op"].as_str().expect("op") {
        "inspect" => packs::inspect(
            package_root,
            &text("workspace"),
            &text("id"),
            case["check_package"].as_bool().expect("bool"),
        ),
        "list" => packs::list(package_root, &text("workspace")),
        "compare" => packs::compare(package_root, &text("workspace"), &text("id")),
        "schema" => {
            let input = value::decode(&text("input"), 512).expect("input JSON");
            let document = value::decode(&text("schema"), 512).expect("schema JSON");
            schema::handle(&input, &document, "input.schema.json").map(Value::Object)
        }
        "span" => {
            let span = declaration_span::find(text("source").as_bytes(), &text("symbol"))
                .map_err(|unsupported| SeamError::unavailable("span", unsupported.0))?;
            Ok(
                json!({"resolution": span.resolution, "start_line": span.start_line, "end_line": span.end_line}),
            )
        }
        "graph" => graph_read::graph(package_root, &text("workspace")),
        other => panic!("unknown op {other}"),
    }
}

fn line(result: &Result<Value, SeamError>) -> String {
    let document = match result {
        Ok(document) => json!({"ok": document}),
        Err(error) => json!({"error": error.to_value()}),
    };
    value::encode_cli(&document).expect("encodes")
}

#[test]
fn rust_matches_php_on_valid_and_invalid_packs_schemas_and_sources() {
    let repo = repo();
    if let Err(reason) = oracle_available(&repo) {
        eprintln!("SKIPPED php_corpus: the PHP oracle is unavailable: {reason}");
        return;
    }
    let root = std::env::temp_dir().join(format!("molly-seams-corpus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");
    let root = root.canonicalize().expect("real path");
    let mut corpus = Corpus {
        root: root.clone(),
        cases: Vec::new(),
        count: 0,
    };
    build_packs(&mut corpus);
    build_locks(&mut corpus);
    build_schemas(&mut corpus);
    build_spans(&mut corpus);
    build_graphs(&mut corpus);

    let cases_file = root.join("cases.json");
    let ops: Vec<&Value> = corpus.cases.iter().map(|case| &case.op).collect();
    write(&cases_file, serde_json::to_string(&ops).expect("encode"));
    let mut command = Command::new("php");
    command
        .args([
            "-d",
            "variables_order=EGPCS",
            "crates/molly-seams/tests/php_oracle.php",
        ])
        .arg(&cases_file)
        .current_dir(&repo);
    for name in LEAKED_ENV {
        command.env_remove(name);
    }
    let output = command.output().expect("php runs");
    assert!(
        output.status.success(),
        "php_oracle.php failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), corpus.cases.len(), "one PHP line per case");

    let mut failures = Vec::new();
    let (mut accepted, mut rejected) = (0, 0);
    for (case, php_line) in corpus.cases.iter().zip(lines) {
        let result = rust(&case.op, &repo);
        let php: Value = serde_json::from_str(php_line).expect("PHP line is JSON");
        let php_error = php.get("error");
        match (&result, php_error) {
            (Ok(_), None) => accepted += 1,
            _ => rejected += 1,
        }
        let matches = if case.exact {
            line(&result) == php_line
        } else {
            match (&result, php_error) {
                (Ok(rust_errors), None) => {
                    let php_errors = &php["ok"];
                    let empty = |errors: &Value| {
                        errors.as_object().is_none_or(serde_json::Map::is_empty)
                            && errors.as_array().is_none_or(Vec::is_empty)
                    };
                    empty(rust_errors) == empty(php_errors)
                }
                (Err(error), Some(php_error)) => php_error["code"] == json!(error.code),
                _ => false,
            }
        };
        if !matches {
            failures.push(format!(
                "{}\n  php:  {}\n  rust: {}",
                case.name,
                &php_line[..php_line.len().min(600)],
                &line(&result)[..line(&result).len().min(600)]
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        failures.is_empty(),
        "{} of {} cases differ ({accepted} accepted, {rejected} rejected by PHP or Rust):\n{}",
        failures.len(),
        corpus.cases.len(),
        failures.join("\n")
    );
    assert!(
        accepted > 20 && rejected > 60,
        "the corpus covers both outcomes"
    );
}
