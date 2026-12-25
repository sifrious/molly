import Foundation

/// Who the Ask panel of a run can ask.
enum AskProvider: String, CaseIterable, Sendable {
    case ollama
    case claudeCode = "claude_code"
    case openAICompatible = "openai_compatible"

    var title: String {
        switch self {
        case .ollama: return "Local Ollama"
        case .claudeCode: return "Claude (Claude Code)"
        case .openAICompatible: return "Other (OpenAI-compatible)"
        }
    }

    /// The name `MOLLY_PROVIDERS` has for the provider a question goes to. A loopback endpoint is a
    /// local model server and counts as `ollama`. No list can name another endpoint, which this
    /// panel reaches with `OPENAI_API_KEY`.
    func listName(endpoint: String) -> String {
        switch self {
        case .ollama: return "ollama"
        case .claudeCode: return "claude-code"
        case .openAICompatible:
            return AskModelEndpointPolicy.isLoopback(endpoint) ? "ollama" : "OPENAI_API_KEY"
        }
    }
}

/// The providers `MOLLY_PROVIDERS` allows in the selected app, as `molly:providers --json` prints
/// them. Molly reads the variable, so the panel and a run in that app follow the same list.
struct AskProviderList: Sendable, Equatable {
    static let command = ["molly:providers", "--json"]

    var limited: Bool
    var allowed: [String]

    init?(_ outcome: CommandOutcome) {
        guard outcome.succeeded, outcome.exitCode == 0,
              let limited = outcome.json?["limited"]?.bool,
              let allowed = outcome.json?["allowed"]?.array else { return nil }
        self.limited = limited
        self.allowed = allowed.compactMap(\.string)
    }

    func allows(_ name: String) -> Bool { !limited || allowed.contains(name) }

    /// The providers to offer. `openAICompatible` stays while a local endpoint is allowed.
    var offered: [AskProvider] {
        AskProvider.allCases.filter { provider in
            provider == .claudeCode ? allows("claude-code") : allows("ollama")
        }
    }

    /// Why the question may not be sent, or `nil` when it may. A list that could not be read
    /// refuses every provider, because it may leave this one out.
    static func refusal(_ provider: AskProvider, endpoint: String, outcome: CommandOutcome) -> String? {
        guard let list = AskProviderList(outcome) else {
            let detail = outcome.detail.isEmpty ? outcome.headline : outcome.detail
            return "No model was called, because Molly could not read which providers this app allows. \(outcome.headline). \(detail)"
        }
        let name = provider.listName(endpoint: endpoint)
        guard !list.allows(name) else { return nil }
        return "No model was called, because MOLLY_PROVIDERS does not allow \(name) in this app. It allows \(list.allowed.joined(separator: ", "))."
    }
}

/// Asks Claude Code one question with the login of the `claude` command. The process has the same
/// isolation as Molly's `claude-code` provider: an empty folder, no tools, no saved settings, no
/// MCP server, and an environment without API keys or a cloud provider switch.
struct ClaudeQuestion: Sendable {
    enum Answer: Sendable, Equatable {
        case reply(String)
        case failed(String)
    }

    static let inherited = ["HOME", "PATH", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL", "CLAUDE_CONFIG_DIR"]

    var environment: [String: String] = ProcessInfo.processInfo.environment
    var timeout: TimeInterval = 180

    /// `claude` from `MOLLY_CLAUDE_BIN`, the usual install folders, or PATH.
    func program(isExecutable: (String) -> Bool) -> [String] {
        let home = environment["HOME"] ?? NSHomeDirectory()
        if let override = environment["MOLLY_CLAUDE_BIN"], !override.trimmingCharacters(in: .whitespaces).isEmpty {
            return override.hasPrefix("/") ? [override] : ["/usr/bin/env", override]
        }
        let usual = ["\(home)/.local/bin/claude", "/opt/homebrew/bin/claude", "/usr/local/bin/claude"]
        return usual.first(where: isExecutable).map { [$0] } ?? ["/usr/bin/env", "claude"]
    }

    func childEnvironment() -> [String: String] {
        var env = environment.filter { Self.inherited.contains($0.key) }
        env["PATH"] = ["/opt/homebrew/bin", "/usr/local/bin", env["PATH"] ?? "/usr/bin:/bin:/usr/sbin:/sbin"].joined(separator: ":")
        return env
    }

    /// An empty model leaves the choice to Claude Code.
    static func arguments(model: String) -> [String] {
        ["--print", "--output-format", "json"] + (model.isEmpty ? [] : ["--model", model]) + [
            "--no-session-persistence", "--safe-mode", "--disable-slash-commands", "--strict-mcp-config",
            "--setting-sources", "", "--permission-mode", "dontAsk", "--tools", "",
        ]
    }

    static func validModel(_ name: String) -> Bool {
        name.isEmpty || name.range(of: "\\A[A-Za-z0-9][A-Za-z0-9._:/@-]{0,119}\\z", options: .regularExpression) != nil
    }

    /// Why this login may not be used, or `nil` for the subscription login. An API key or a cloud
    /// provider bills each request, and this panel has no permission to spend.
    static func loginProblem(_ status: JSONValue?) -> String? {
        guard let status else { return "could not read `claude auth status`" }
        guard status["loggedIn"]?.bool == true else { return "Claude Code is not logged in. Run `claude auth login`" }
        guard status["authMethod"]?.string == "claude.ai", (status["apiProvider"]?.string ?? "firstParty") == "firstParty" else {
            return "Claude Code is not using the subscription login (claude.ai)"
        }
        return nil
    }

    static func answer(stdout: String, exitCode: Int32) -> Answer {
        let parsed = JSONValue.parse(stdout)
        let result = parsed?.array?.last { $0["type"]?.string == "result" } ?? parsed
        guard let result, let text = result["result"]?.string else {
            return .failed("Claude Code did not return an answer (exit code \(exitCode)).")
        }
        if result["is_error"]?.bool == true || exitCode != 0 {
            return .failed("Claude Code returned an error: \(text.prefix(600))")
        }
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return .failed("Claude Code returned an empty answer.")
        }
        return .reply(text)
    }

    func ask(_ prompt: String, model: String) async -> Answer {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(returning: self.askBlocking(prompt, model: model.trimmingCharacters(in: .whitespacesAndNewlines)))
            }
        }
    }

    private func askBlocking(_ prompt: String, model: String) -> Answer {
        guard Self.validModel(model) else { return .failed("No model was called, because \(model) is not a model name.") }
        let files = FileManager.default
        let root = files.temporaryDirectory.appendingPathComponent("molly-ask-\(UUID().uuidString)")
        let work = root.appendingPathComponent("work")
        let promptFile = root.appendingPathComponent("prompt.txt")
        defer { try? files.removeItem(at: root) }
        guard (try? files.createDirectory(at: work, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])) != nil,
              files.createFile(atPath: promptFile.path, contents: Data(prompt.utf8), attributes: [.posixPermissions: 0o600]),
              let input = FileHandle(forReadingAtPath: promptFile.path) else {
            return .failed("No model was called, because a temporary folder for Claude Code could not be made.")
        }
        defer { try? input.close() }

        let program = program { files.isExecutableFile(atPath: $0) }
        let run = { (arguments: [String], stdin: FileHandle, seconds: TimeInterval) in
            MollyRunner.runBlocking(
                Invocation(executable: program[0], arguments: Array(program.dropFirst()) + arguments, cwd: work.path),
                environment: childEnvironment(), stdin: stdin, timeout: seconds
            )
        }
        let login = run(["auth", "status"], .nullDevice, 20)
        if login.launchError != nil || login.exitCode == 127 {
            return .failed("No model was called, because the `claude` command did not start. Install Claude Code, or set MOLLY_CLAUDE_BIN to its path and relaunch Bloom.")
        }
        if let problem = Self.loginProblem(JSONValue.parse(login.stdout)) {
            return .failed("No model was called, because \(problem).")
        }
        let output = run(Self.arguments(model: model), input, timeout)
        if output.timedOut { return .failed("Claude Code did not answer within \(Int(timeout)) seconds.") }
        return Self.answer(stdout: output.stdout, exitCode: output.exitCode)
    }
}
