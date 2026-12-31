import Foundation

// Plain assertions so the core compiles and runs without XCTest or a Bloom checkout.
nonisolated(unsafe) var failures: [String] = []
nonisolated(unsafe) var passed = 0

func check(_ condition: @autoclosure () -> Bool, _ name: String) {
    if condition() {
        passed += 1
    } else {
        failures.append(name)
        print("FAIL \(name)")
    }
}

// JSON parsing
let noisy = "PHP Deprecated: something\n{\"status\":\"ok\",\"projects\":[{\"id\":\"p1\",\"approved\":true,\"count\":3}]}\n"
let parsed = JSONValue.parse(noisy)
check(parsed?["status"]?.string == "ok", "parse takes the JSON line after PHP warnings")
check(parsed?.at("projects")?.array?.first?["approved"]?.bool == true, "booleans stay booleans")
check(parsed?.at("projects")?.array?.first?["count"]?.int == 3, "integers read as Int")
check(JSONValue.parse("not json") == nil, "plain text is not JSON")
check(JSONValue.parse("{\"a\":null}")?["a"]?.isNull == true, "null is kept")

// Classification
func classify(_ command: String, exit: Int32, out: String, err: String = "", env: Bool = false) -> CommandFailure {
    CommandOutcome.classify(command: command, exitCode: exit, stdout: out, stderr: err, usedEnvPHP: env).1
}
check(classify("molly:tasks", exit: 0, out: "{\"tasks\":[]}") == .none, "tasks payload succeeds")
check(classify("molly:worker", exit: 1, out: "", err: "\n  Command \"molly:worker\" is not defined.\n") == .commandNotAvailable("molly:worker"), "missing command is not available, not an error")
check(classify("molly:glossary", exit: 1, out: "  There are no commands defined in the \"molly:glossary\" namespace.") == .commandNotAvailable("molly:glossary"), "missing namespace is not available")
check(classify("molly:tasks", exit: 127, out: "", err: "env: php: No such file or directory", env: true) == .phpMissing, "env php exit 127 means PHP is missing")
check(classify("molly:tasks", exit: 1, out: "{\"tasks\":[],\"error\":\"TASK_LIMIT_INVALID\"}") == .errorPayload("TASK_LIMIT_INVALID"), "top-level error string is an error")
check(classify("molly:start", exit: 1, out: "{\"id\":null,\"status\":\"error\",\"report\":{\"error\":\"TASK_NOT_FOUND\"}}") == .errorPayload("TASK_NOT_FOUND"), "status error reads report.error")
check(classify("molly:start", exit: 1, out: "{\"id\":\"r1\",\"status\":\"failed\",\"report\":{}}") == .none, "a failed run is data, not a command error")
check(classify("molly:tasks", exit: 1, out: "Illuminate\\Database\\QueryException") == .notJSON, "stack trace without JSON is notJSON")

// PHP lookup order
let herd = PHPLocator.herdPath
check(PHPLocator.resolve(environment: ["MOLLY_PHP_BINARY": "/custom/php"]) { $0 == "/custom/php" || $0 == herd } == "/custom/php", "MOLLY_PHP_BINARY wins")
check(PHPLocator.resolve(environment: [:]) { $0 == herd || $0 == "/opt/homebrew/bin/php" } == herd, "Herd before Homebrew")
check(PHPLocator.resolve(environment: [:]) { $0 == "/usr/local/bin/php" } == "/usr/local/bin/php", "falls through to /usr/local/bin")
check(PHPLocator.resolve(environment: [:]) { _ in false } == nil, "nil means /usr/bin/env php")

// Project index and host resolution
let temp = FileManager.default.temporaryDirectory.appendingPathComponent("molly-surfaces-tests-\(UUID().uuidString)")
let home = temp.appendingPathComponent("molly-home")
let appWithArtisan = temp.appendingPathComponent("app-one")
let appWithout = temp.appendingPathComponent("app-two")
try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
for app in [appWithArtisan, appWithout] {
    try FileManager.default.createDirectory(at: app.appendingPathComponent(".molly"), withIntermediateDirectories: true)
    try "{\"id\":\"\(app.lastPathComponent)\",\"name\":\"\(app.lastPathComponent)\",\"source\":\"init\",\"created_at\":\"2026-09-27\"}"
        .write(to: app.appendingPathComponent(".molly/project.json"), atomically: true, encoding: .utf8)
}
try "#!/usr/bin/env php".write(to: appWithArtisan.appendingPathComponent("artisan"), atomically: true, encoding: .utf8)
try "[\"\(appWithout.path)\",\"\(appWithArtisan.path)\"]".write(to: home.appendingPathComponent("projects.json"), atomically: true, encoding: .utf8)

let index = MollyProjectIndex(environment: ["MOLLY_HOME": home.path])
let loaded = index.load()
check(loaded.projects.count == 2 && loaded.problem == nil, "index lists both projects")
check(loaded.projects.first(where: { $0.path == appWithArtisan.path })?.hasArtisan == true, "artisan file detected")
check(MollyProjectIndex.resolveHost(selected: nil, environment: [:], projects: loaded.projects) == appWithArtisan.path, "first project with artisan hosts commands")
check(MollyProjectIndex.resolveHost(selected: appWithout.path, environment: [:], projects: loaded.projects) == appWithArtisan.path, "a selection without artisan falls back")
check(MollyProjectIndex.resolveHost(selected: nil, environment: [:], projects: []) == nil, "no projects means no host")
check(MollyProjectIndex(environment: ["MOLLY_HOME": temp.appendingPathComponent("missing").path]).load().projects.isEmpty, "missing index is empty, not an error")
try? FileManager.default.removeItem(at: temp)

// Invocation display
let invocation = Invocation(executable: "/opt/example/Application Support/Herd/bin/php", arguments: ["artisan", "molly:create", "Fix the greeting", "--json"], cwd: "/tmp/app")
check(invocation.display == "cd /tmp/app && '/opt/example/Application Support/Herd/bin/php' artisan molly:create 'Fix the greeting' --json", "display quotes paths and prompts")

// Runner
let noHostOutcome = await MollyRunner().artisan(["molly:tasks", "--json"], host: nil)
let big = await MollyRunner().run(Invocation(executable: "/bin/sh", arguments: ["-c", "head -c 300000 /dev/zero | tr '\\0' a; echo err >&2"], cwd: ""))
check(noHostOutcome.failure == .noHost && noHostOutcome.exitCode == -1, "no host never starts a process")
check(big.stdout.count == 300_000 && big.stderr == "err\n", "large output does not block the pipe")

// Usage and subscriptions
let usage = JSONValue.parse("{\"providers\":[{\"provider\":\"openai-api\",\"cost_class\":\"metered\",\"routing\":{\"eligible\":false,\"rank\":null,\"reason\":\"Metered spend is off.\"}},{\"provider\":\"claude-code\",\"cost_class\":\"subscription\",\"routing\":{\"eligible\":true,\"rank\":2,\"reason\":\"Included.\"}},{\"provider\":\"ollama\",\"cost_class\":\"local\",\"freshness\":\"live\",\"observed_at\":\"2026-12-07T04:00:00Z\",\"routing\":{\"eligible\":true,\"rank\":1,\"reason\":\"Free.\"}},{\"provider\":\"cursor\",\"cost_class\":\"subscription\",\"routing\":{\"eligible\":false,\"reason\":\"Not configured.\"}}]}")!
let usageOrder = UsageFormat.ordered(usage["providers"]!.array!).compactMap { $0["provider"]?.string }
check(usageOrder == ["ollama", "claude-code", "cursor", "openai-api"], "usage lists eligible providers in routing order, then the rest local, subscription, metered")
check(UsageFormat.amount(.number(46_805_123_072), unit: "bytes_memory") == "46.8 GB", "memory reads in GB")
check(UsageFormat.amount(.number(1500), unit: "output_tokens") == "1.5k output tokens", "tokens read in thousands")
check(UsageFormat.amount(.null, unit: "output_tokens") == nil, "an unread amount stays unreported")
check(UsageFormat.route(usage["providers"]!.array![2]["routing"]) == "Use #1: Free.", "eligible route names its rank")
check(UsageFormat.route(usage["providers"]!.array![0]["routing"]) == "Not used: Metered spend is off.", "ineligible route says why")
check(UsageFormat.freshness(usage["providers"]!.array![2]) == "live (read 2026-12-07T04:00:00Z)", "freshness names when Molly read it")
check(UsageFormat.cost("metered").contains("costs money"), "metered cost says it costs money")


// CustomLoopStepStore (canonical loop-steps.json schema, resolution, reorder, PromptsSidecarReader)
do {
    let tmpDir = FileManager.default.temporaryDirectory.appendingPathComponent("molly-bloom-steps-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
    let tmp = tmpDir.appendingPathComponent(CustomLoopStepStore.filename)
    check(CustomLoopStepStore.defaultURL(environment: ["MOLLY_STATE_DIR": tmpDir.path]).lastPathComponent == "loop-steps.json", "default store file is loop-steps.json")
    check(CustomLoopStepStore.defaultURL(project: "/work/app", environment: [:]).path == "/work/app/.molly/runs/loop-steps.json", "steps are saved where a run of the project reads them")
    check(CustomLoopStepStore.defaultURL(project: "/work/app", environment: ["MOLLY_STATE_DIR": "/state"]).path == "/state/loop-steps.json", "MOLLY_STATE_DIR wins over the project")
    var steps: [CustomLoopStep] = [
        CustomLoopStep(id: "s-sub", name: "Subset", enabled: true, order: 30, hook: .beforeImplement, scopeKind: .subset, scopeValue: "resources/views/*", instructions: "Open empty details"),
        CustomLoopStep(id: "s-proj", name: "Project", enabled: true, order: 20, hook: .duringImplement, scopeKind: .project, scopeValue: "molly", instructions: "Unset DB env vars"),
        CustomLoopStep(id: "s-inst", name: "Install", enabled: true, order: 10, hook: .beforeImplement, scopeKind: .install, scopeValue: "", instructions: "Author as Mary Perry"),
    ]
    try CustomLoopStepStore.save(steps, to: tmp)
    let rawJSON = try String(contentsOf: tmp, encoding: .utf8)
    check(rawJSON.contains("\"scope_kind\"") && rawJSON.contains("\"scope_value\"") && rawJSON.contains("\"instructions\"") && rawJSON.contains("\"created_at_ms\""), "saved JSON uses canonical Rust CustomStep field names")
    let reloaded = CustomLoopStepStore.load(from: tmp)
    check(reloaded.count == 3, "custom steps round-trip through JSON")
    let resolved = CustomLoopStepStore.resolve(reloaded, repo: "/workspace/molly", taskID: "MME-9834", files: ["resources/views/project-graph.blade.php"], isRepair: false)
    check(resolved.map(\.id) == ["s-inst", "s-proj", "s-sub"], "custom steps resolve install -> project -> subset")
    CustomLoopStepStore.move(&steps, id: "s-sub", direction: 1)
    check(steps[1].id == "s-sub", "custom steps reorder cleanly")

    let runDir = tmpDir.appendingPathComponent("run-demo")
    try FileManager.default.createDirectory(at: runDir, withIntermediateDirectories: true)
    try "{\"attempt\":1,\"stage\":\"implement\",\"prompt\":\"Hello sidecar\"}\n".write(to: runDir.appendingPathComponent("prompts.jsonl"), atomically: true, encoding: .utf8)
    let turns = PromptsSidecarReader.load(runID: "run-demo", environment: ["MOLLY_STATE_DIR": tmpDir.path])
    check(turns.count == 1 && turns[0].prompt == "Hello sidecar", "PromptsSidecarReader loads prompts.jsonl")

    let askPrompt = AskModelPromptBuilder.buildPrompt(runID: "r1", step: "verify", summary: "PASS", question: "Why did it pass?")
    check(askPrompt.contains("r1") && askPrompt.contains("verify"), "ask model prompt includes run and step")

    // Security regressions: WorkspaceSourceReader refuses .env, secret content, and oversized files
    let secWs = tmpDir.appendingPathComponent("sec-ws")
    try FileManager.default.createDirectory(at: secWs, withIntermediateDirectories: true)
    try "APP_SECRET=super-secret\n".write(to: secWs.appendingPathComponent(".env"), atomically: true, encoding: .utf8)
    try "let ok = 42\n".write(to: secWs.appendingPathComponent("ok.swift"), atomically: true, encoding: .utf8)
    try String(repeating: "a", count: 300_000).write(to: secWs.appendingPathComponent("big.swift"), atomically: true, encoding: .utf8)
    check(WorkspaceSourceReader.readExcerpt(workspace: secWs.path, filePath: ".env") == nil, "WorkspaceSourceReader refuses .env")
    check(WorkspaceSourceReader.readExcerpt(workspace: secWs.path, filePath: "big.swift") == nil, "WorkspaceSourceReader refuses oversized files")
    check(WorkspaceSourceReader.readExcerpt(workspace: secWs.path, filePath: "ok.swift")?.contains("let ok = 42") == true, "WorkspaceSourceReader reads normal workspace file")
    let indexedFile = JSONValue.object(["id": .string("node-ok"), "type": .string("file"), "key": .string("ok.swift")])
    let unindexedNode = JSONValue.object(["type": .string("file"), "key": .string("ok.swift")])
    let taskNode = JSONValue.object(["id": .string("node-task"), "type": .string("task"), "key": .string("ok.swift"), "label": .string("ok.swift")])
    check(WorkspaceSourceReader.readIndexedNodeExcerpt(workspace: secWs.path, node: indexedFile)?.contains("let ok = 42") == true, "indexed file node shows its live preview")
    check(WorkspaceSourceReader.readIndexedNodeExcerpt(workspace: secWs.path, node: unindexedNode) == nil, "node without an indexed id is refused")
    check(WorkspaceSourceReader.readIndexedNodeExcerpt(workspace: secWs.path, node: taskNode) == nil, "non-file node does not turn its label into a file read")
    check(WorkspaceSourceReader.readIndexedNodeExcerpt(workspace: secWs.path, node: JSONValue.object(["id": .string("node-env"), "type": .string("file"), "key": .string(".env")])) == nil, "indexed secret path is refused")

    // Security regressions: AskModelEndpointPolicy never sends keys to loopback or unapproved hosts
    let lbDec = AskModelEndpointPolicy.evaluate(endpoint: "http://127.0.0.1:11434/v1/chat/completions", apiKey: "sk-secret")
    check(lbDec.allowed && !lbDec.sendBearerToken, "loopback allowed without sending bearer token")
    let evilDec = AskModelEndpointPolicy.evaluate(endpoint: "https://evil.example/v1/chat/completions", apiKey: "sk-secret")
    check(!evilDec.allowed && !evilDec.sendBearerToken, "unapproved remote host rejected even when key is set")
    let oaiDec = AskModelEndpointPolicy.evaluate(endpoint: "https://api.openai.com/v1/chat/completions", apiKey: "sk-secret")
    check(oaiDec.allowed && oaiDec.sendBearerToken, "configured OpenAI host allowed with key")
} catch {
    check(false, "custom steps test threw: \(error)")
}


// Edit step, merged prompt+reply sidecar, and workspace-confined source reader tests
do {
    var steps = [
        CustomLoopStep(id: "s-edit", name: "Old name", enabled: true, order: 10, hook: .beforeImplement, scopeKind: .install, scopeValue: "", instructions: "Old rule", model: nil, createdAtMs: 1, updatedAtMs: 1),
    ]
    let ok = CustomLoopStepStore.replaceStep(&steps, id: "s-edit", name: "New name", scopeKind: .subset, scopeValue: "src/**", hook: .beforeRepair, instructions: "New rule", model: "qwen3-vl:2b-instruct")
    check(ok, "replaceStep returns true")
    check(steps[0].name == "New name" && steps[0].scopeKind == .subset && steps[0].scopeValue == "src/**" && steps[0].hook == .beforeRepair && steps[0].model == "qwen3-vl:2b-instruct", "replaceStep updates fields")

    let tmpDir = FileManager.default.temporaryDirectory.appendingPathComponent("molly-bloom-sidecar-\(UUID().uuidString)")
    let runDir = tmpDir.appendingPathComponent("run-test-1")
    try? FileManager.default.createDirectory(at: runDir, withIntermediateDirectories: true)
    let jsonl = """
    {"attempt":1,"stage":"implement","prompt":"Fix the bug"}
    {"attempt":1,"stage":"implement","response":"Updated widget counter to 2"}
    """
    try? jsonl.write(to: runDir.appendingPathComponent("prompts.jsonl"), atomically: true, encoding: .utf8)
    let turns = PromptsSidecarReader.load(runID: "run-test-1", environment: ["MOLLY_STATE_DIR": tmpDir.path])
    check(turns.count == 1 && turns[0].prompt == "Fix the bug" && turns[0].response == "Updated widget counter to 2", "PromptsSidecarReader merges prompt and response")

    let sampleFile = tmpDir.appendingPathComponent("hello.swift")
    try? "let x = 1\nlet y = 2\n".write(to: sampleFile, atomically: true, encoding: .utf8)
    let excerpt = WorkspaceSourceReader.readExcerpt(workspace: tmpDir.path, filePath: "hello.swift")
    check(excerpt?.contains("1 | let x = 1") == true, "WorkspaceSourceReader reads line-numbered source")
    check(WorkspaceSourceReader.readExcerpt(workspace: tmpDir.path, filePath: "../etc/passwd") == nil, "WorkspaceSourceReader rejects traversal")
}

// The Ask panel follows MOLLY_PROVIDERS of the selected app
do {
    func providers(_ out: String, exit: Int32 = 0, err: String = "") -> CommandOutcome {
        let (json, failure) = CommandOutcome.classify(command: "molly:providers", exitCode: exit, stdout: out, stderr: err, usedEnvPHP: false)
        return CommandOutcome(invocation: Invocation(executable: "php", arguments: [], cwd: ""), exitCode: exit, stdout: out, stderr: err, json: json, failure: failure)
    }
    let remote = "https://api.openai.com/v1/chat/completions"
    let loopback = "http://127.0.0.1:11434/v1/chat/completions"
    func refused(_ provider: AskProvider, _ endpoint: String, _ outcome: CommandOutcome) -> Bool {
        AskProviderList.refusal(provider, endpoint: endpoint, outcome: outcome) != nil
    }

    let open = providers(#"{"status":"ok","limited":false,"allowed":["claude-code","anthropic","ollama","amp","typesafe"]}"#)
    check(!refused(.ollama, "", open) && !refused(.openAICompatible, remote, open) && !refused(.openAICompatible, loopback, open) && !refused(.claudeCode, "", open), "without a list every provider may be asked")
    check(AskProviderList(open)?.offered == [.ollama, .claudeCode, .openAICompatible], "without a list Ollama stays first")

    let anthropicAndOllama = providers(#"{"status":"ok","limited":true,"allowed":["anthropic","ollama"]}"#)
    check(!refused(.ollama, "", anthropicAndOllama), "anthropic-api alias list keeps Ollama enabled")

    let claude = providers(#"{"status":"ok","limited":true,"allowed":["claude-code","anthropic"]}"#)
    check(refused(.ollama, "", claude) && refused(.openAICompatible, loopback, claude) && refused(.openAICompatible, remote, claude), "a Claude list refuses Ollama and every endpoint")
    check(!refused(.claudeCode, "", claude) && AskProviderList(claude)?.offered == [.claudeCode], "a Claude list offers Claude alone")

    let local = providers(#"{"status":"ok","limited":true,"allowed":["ollama"]}"#)
    check(!refused(.ollama, "", local) && !refused(.openAICompatible, loopback, local), "an Ollama list allows local servers")
    check(refused(.openAICompatible, remote, local) && refused(.claudeCode, "", local) && refused(.openAICompatible, "http://127.evil.example/v1", local), "an Ollama list refuses Claude and every other host")

    let unread = [
        providers(#"{"status":"error","error":"PROVIDERS_INVALID: MOLLY_PROVIDERS names \"x\""}"#, exit: 1),
        providers("", exit: 1, err: "Command \"molly:providers\" is not defined."),
        providers("", exit: 255, err: "PHP Fatal error"),
        providers(#"{"status":"ok"}"#),
        providers(#"{"status":"ok","limited":false,"allowed":[]}"#, exit: 1),
    ]
    check(unread.allSatisfy { outcome in AskProvider.allCases.allSatisfy { refused($0, loopback, outcome) } }, "a list that cannot be read refuses every provider")
    check(AskProviderList.refusal(.ollama, endpoint: "", outcome: unread[0])?.contains("PROVIDERS_INVALID") == true, "the refusal names an invalid list")
    check(AskProviderList.refusal(.ollama, endpoint: "", outcome: unread[2])?.hasSuffix("molly:providers exited with 255. PHP Fatal error") == true, "a broken app shows its error text")
    check(AskProviderList.refusal(.openAICompatible, endpoint: "", outcome: local)?.contains("Enter an OpenAI-compatible endpoint URL") == true, "an empty endpoint is asked for")
    check(AskProviderList(providers(#"{"status":"ok","limited":true,"allowed":["amp"]}"#))?.offered == [], "a list this panel cannot use offers nobody")
    check(AskProviderList.refusal(.ollama, endpoint: "", outcome: unread[1])?.contains("Update sifrious/molly") == true, "an older Molly asks for an update")
}

// Claude Code answers through a stand-in for the claude command
do {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("molly-ask-test-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let fake = dir.appendingPathComponent("claude").path
    func ask(_ login: String, _ reply: String, prompt: String = "Why?", model: String = "", timeout: TimeInterval = 20) async -> ClaudeQuestion.Answer {
        try? FileManager.default.removeItem(atPath: dir.path + "/asked")
        let script = "#!/bin/sh\nif [ \"$1\" = auth ]; then echo '\(login)'; exit 0; fi\n/bin/ls -A > \(dir.path)/folder\nenv > \(dir.path)/env\nprintf '%s\\n' \"$@\" > \(dir.path)/args\n/bin/cat > \(dir.path)/asked\n\(reply)\n"
        _ = FileManager.default.createFile(atPath: fake, contents: Data(script.utf8), attributes: [.posixPermissions: 0o755])
        let environment = ["HOME": dir.path, "PATH": "/usr/bin:/bin", "MOLLY_CLAUDE_BIN": fake, "ANTHROPIC_API_KEY": "sk-secret", "CLAUDE_CODE_USE_BEDROCK": "1"]
        return await ClaudeQuestion(environment: environment, timeout: timeout).ask(prompt, model: model)
    }
    func saw(_ file: String) -> String? { try? String(contentsOfFile: dir.path + "/" + file, encoding: .utf8) }
    let subscription = #"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty"}"#
    let good = #"echo '{"type":"result","is_error":false,"result":"Because the test failed."}'"#

    let long = String(repeating: "a long question ", count: 20_000)
    let answer = await ask(subscription, good, prompt: long, model: "claude-test")
    check(answer == .reply("Because the test failed."), "Claude Code's result is the answer")
    check(saw("asked") == long && saw("args")?.contains("a long question") == false, "the question goes to stdin, never to the arguments")
    check(saw("args")?.contains("--model\nclaude-test\n") == true && saw("args")?.hasSuffix("--tools\n\n") == true, "the model is named and no tool is allowed")
    check(saw("folder") == "" && saw("env")?.contains("sk-secret") == false && saw("env")?.contains("BEDROCK") == false, "Claude Code runs in an empty folder without keys or a cloud provider switch")
    _ = await ask(subscription, good)
    check(saw("args")?.contains("--model") == false, "an empty model is left to Claude Code")

    for login in [#"{"loggedIn":false}"#, #"{"loggedIn":true,"authMethod":"api_key"}"#, #"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"bedrock"}"#, "not json"] {
        let refused = await ask(login, good)
        if case .failed = refused { check(saw("asked") == nil, "no question is sent with login \(login)") } else { check(false, "login \(login) is refused") }
    }
    let failed = await ask(subscription, #"echo '{"type":"result","is_error":true,"result":"limit reached"}'"#)
    check(failed == .failed("Claude Code returned an error: limit reached"), "an error result is not shown as an answer")
    let old = await ask(subscription, "echo 'unknown option --safe-mode' >&2; exit 1")
    check(old == .failed("Claude Code did not return an answer (exit code 1). unknown option --safe-mode"), "a run without a result shows its error text")
    let declined = await ask(subscription, #"echo '{"type":"result","is_error":false,"stop_reason":"refusal","result":"No."}'"#)
    check(declined == .failed("Claude refused the question."), "a refusal is not shown as an answer")
    var started = Date()
    let slow = await ask(subscription, "sleep 8; touch \(dir.path)/late", timeout: 1)
    check(slow == .failed("Claude Code did not answer in 1 s, so Molly stopped it.") && Date().timeIntervalSince(started) < 5, "a slow question is stopped, with a child of claude running")
    let left = await MollyRunner().run(Invocation(executable: "/bin/sh", arguments: ["-c", "ps -A -o args= | grep -c '^sleep 8$'"], cwd: ""))
    check(left.stdout == "0\n", "stopping a question ends the processes under it")
    #if os(macOS)
    // On Linux, Foundation reports an exit only after every child of the process has ended.
    started = Date()
    let leftover = await ask(subscription, "sleep 8 &\n\(good)", timeout: 6)
    check(leftover == .reply("Because the test failed.") && Date().timeIntervalSince(started) < 5, "a process claude leaves behind does not hold the answer")
    #endif
    let badModel = await ask(subscription, good, model: "--resume")
    check(badModel == .failed("No model was called, because --resume is not a model name."), "a flag is not a model name")
    let missing = await ClaudeQuestion(environment: ["HOME": dir.path, "MOLLY_CLAUDE_BIN": "/nowhere/claude"]).ask("Why?", model: "")
    if case .failed(let reason) = missing { check(reason.contains("did not start"), "a missing claude command is named") } else { check(false, "a missing claude command fails") }
    try? FileManager.default.removeItem(at: dir)
} catch {
    check(false, "Claude question test threw: \(error)")
}

print("\(passed) passed, \(failures.count) failed")
exit(failures.isEmpty ? 0 : 1)
